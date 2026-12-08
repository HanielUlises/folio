//! Optional Google Drive integration (`drive` feature).
//!
//! Implements the OAuth 2.0 "installed app" flow with PKCE and a loopback
//! redirect, persists the tokens, and exposes a small Drive v3 client. All
//! networking is blocking (`ureq`) and is only ever run on a background thread,
//! never on the UI thread — the UI talks to it through [`DriveState`].

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const SCOPE: &str = "https://www.googleapis.com/auth/drive.readonly";
const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const ABOUT_URL: &str = "https://www.googleapis.com/drive/v3/about?fields=user";

// ── Problems ─────────────────────────────────────────────────────────────────

/// Why a Drive action failed, in terms the person can act on. The raw error
/// (HTTP status, response body, socket error) goes to stderr for debugging and
/// never onto the screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Problem {
    NotSetUp,
    Offline,
    SignInTimedOut,
    SignInCancelled,
    SignInFailed,
    SessionExpired,
    NoAccess,
    NotFound,
    Busy,
    GoogleDown,
    SaveFailed,
    Unexpected,
}

impl Problem {
    /// One short line for the screen.
    pub fn message(self) -> &'static str {
        use crate::i18n::tr;
        match self {
            Problem::NotSetUp => tr("Drive isn't set up on this device."),
            Problem::Offline => tr("No internet connection."),
            Problem::SignInTimedOut => tr("Sign-in took too long. Try again."),
            Problem::SignInCancelled => tr("Sign-in was cancelled."),
            Problem::SignInFailed => tr("Couldn't sign in. Try again."),
            Problem::SessionExpired => tr("Your session expired. Connect again."),
            Problem::NoAccess => tr("Google didn't allow access to Drive."),
            Problem::NotFound => tr("That file is no longer in your Drive."),
            Problem::Busy => tr("Drive is busy. Try again in a minute."),
            Problem::GoogleDown => tr("Drive isn't responding. Try again later."),
            Problem::SaveFailed => tr("Couldn't save the file there."),
            Problem::Unexpected => tr("Something went wrong with Drive. Try again."),
        }
    }
}

/// Note the technical detail for whoever runs Folio from a terminal.
fn log(what: &str, detail: impl std::fmt::Display) {
    eprintln!("folio: drive: {what}: {detail}");
}

/// A failed request, sorted into what it means for the person.
fn http_problem(e: ureq::Error) -> Problem {
    match e {
        ureq::Error::Status(code, r) => {
            let body = r.into_string().unwrap_or_default();
            log(&format!("HTTP {code}"), body.chars().take(300).collect::<String>());
            match code {
                400 if body.contains("invalid_grant") => Problem::SessionExpired,
                401 => Problem::SessionExpired,
                403 if body.contains("ateLimitExceeded") => Problem::Busy,
                403 => Problem::NoAccess,
                404 => Problem::NotFound,
                429 => Problem::Busy,
                500..=599 => Problem::GoogleDown,
                _ => Problem::Unexpected,
            }
        }
        ureq::Error::Transport(t) => {
            log("network", &t);
            match t.kind() {
                ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed | ureq::ErrorKind::Io => Problem::Offline,
                _ => Problem::Unexpected,
            }
        }
    }
}

/// A response that didn't look the way Google documents it.
fn bad_reply(e: impl std::fmt::Display) -> Problem {
    log("unexpected reply", e);
    Problem::Unexpected
}

// ── Paths ────────────────────────────────────────────────────────────────────

fn data_dir() -> PathBuf {
    crate::paths::data_dir()
}
/// Where to put `drive-credentials.json`. On a phone the app's own folder
/// can't be reached, so there it goes in Downloads.
fn creds_path() -> PathBuf {
    if cfg!(target_os = "android") {
        crate::platform::storage_root().join("Download").join("drive-credentials.json")
    } else {
        data_dir().join("drive-credentials.json")
    }
}
fn tokens_path() -> PathBuf { data_dir().join("drive-tokens.json") }
fn recents_path() -> PathBuf { data_dir().join("drive-recents.json") }
/// Where downloaded Drive PDFs are cached for offline reading.
pub fn cache_dir() -> PathBuf { data_dir().join("drive-cache") }
/// The path where the OAuth client credentials must be placed (for messaging).
pub fn credentials_hint() -> String { creds_path().display().to_string() }

// ── Credentials & tokens ─────────────────────────────────────────────────────

#[derive(Clone, Deserialize)]
pub struct Credentials {
    pub client_id: String,
    pub client_secret: String,
}

impl Credentials {
    /// Load from `$FOLIO_GOOGLE_CLIENT_ID` / `$FOLIO_GOOGLE_CLIENT_SECRET`, else
    /// from `drive-credentials.json` in the application data directory. The file
    /// lives outside the repository and is never committed.
    pub fn load() -> Option<Self> {
        if let (Ok(id), Ok(secret)) = (
            std::env::var("FOLIO_GOOGLE_CLIENT_ID"),
            std::env::var("FOLIO_GOOGLE_CLIENT_SECRET"),
        ) {
            return Some(Self { client_id: id, client_secret: secret });
        }
        if let Some(v) = std::fs::read_to_string(creds_path()).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
            // Folio's own {"client_id", "client_secret"}, or the file Google's
            // console downloads, which wraps them in "installed".
            let inner = if v.get("installed").is_some() { &v["installed"] } else { &v };
            if let Ok(c) = serde_json::from_value::<Self>(inner.clone()) {
                return Some(c);
            }
        }
        // A build can carry its own OAuth client (Google treats an installed
        // app's client secret as not confidential): set both variables when
        // building.
        match (option_env!("FOLIO_GOOGLE_CLIENT_ID"), option_env!("FOLIO_GOOGLE_CLIENT_SECRET")) {
            (Some(id), Some(secret)) if !id.is_empty() => Some(Self { client_id: id.into(), client_secret: secret.into() }),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub expiry: u64, // unix seconds
    #[serde(default)]
    pub email: String, // signed-in account, cached for offline display
}

impl Tokens {
    fn load() -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(tokens_path()).ok()?).ok()
    }
    fn save(&self) {
        if let Some(p) = tokens_path().parent() {
            let _ = std::fs::create_dir_all(p);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(tokens_path(), s);
        }
    }
    fn fresh(&self) -> bool {
        !self.access_token.is_empty() && now() < self.expiry.saturating_sub(60)
    }
}

// ── OAuth flow ───────────────────────────────────────────────────────────────

/// A sign-in waiting for the browser to come back with a code.
pub struct Pending {
    listener: TcpListener,
    verifier: String,
    redirect: String,
    /// The Google consent page to open (or copy) in a browser.
    pub url: String,
}

/// Prepare the consent flow: a loopback listener and the URL to open.
pub fn begin(creds: &Credentials) -> Result<Pending, Problem> {
    // PKCE verifier/challenge.
    let mut raw = [0u8; 48];
    getrandom::getrandom(&mut raw).map_err(bad_reply)?;
    let verifier = b64url(&raw);
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));

    // Loopback listener on an ephemeral port.
    let listener = TcpListener::bind("127.0.0.1:0").map_err(bad_reply)?;
    let port = listener.local_addr().map_err(bad_reply)?.port();
    let redirect = format!("http://127.0.0.1:{port}");

    let url = format!(
        "{AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}\
         &code_challenge={}&code_challenge_method=S256&access_type=offline&prompt=select_account%20consent",
        enc(&creds.client_id), enc(&redirect), enc(SCOPE), challenge,
    );
    Ok(Pending { listener, verifier, redirect, url })
}

/// Wait for the browser's redirect and trade the code for tokens.
fn finish(creds: &Credentials, p: Pending) -> Result<Tokens, Problem> {
    let code = wait_for_code(&p.listener)?;

    let body = post_form(TOKEN_URL, &[
        ("client_id", &creds.client_id),
        ("client_secret", &creds.client_secret),
        ("code", &code),
        ("code_verifier", &p.verifier),
        ("grant_type", "authorization_code"),
        ("redirect_uri", &p.redirect),
    ])
    .map_err(|e| if e == Problem::SessionExpired { Problem::SignInFailed } else { e })?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(bad_reply)?;
    let tokens = Tokens {
        access_token: v["access_token"].as_str().ok_or_else(|| bad_reply("no access_token"))?.to_string(),
        refresh_token: v["refresh_token"].as_str().unwrap_or_default().to_string(),
        expiry: now() + v["expires_in"].as_u64().unwrap_or(3600),
        email: String::new(),
    };
    tokens.save();
    Ok(tokens)
}

/// Exchange a refresh token for a new access token.
pub fn refresh(creds: &Credentials, refresh_token: &str) -> Result<Tokens, Problem> {
    let body = post_form(TOKEN_URL, &[
        ("client_id", &creds.client_id),
        ("client_secret", &creds.client_secret),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token"),
    ])?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(bad_reply)?;
    let tokens = Tokens {
        access_token: v["access_token"].as_str().ok_or_else(|| bad_reply("no access_token in refresh"))?.to_string(),
        refresh_token: refresh_token.to_string(),
        expiry: now() + v["expires_in"].as_u64().unwrap_or(3600),
        // Preserve the cached account name across token refreshes.
        email: Tokens::load().map(|t| t.email).unwrap_or_default(),
    };
    tokens.save();
    Ok(tokens)
}

/// Ensure a usable access token, refreshing if the current one has expired.
fn ensure(creds: &Credentials, tokens: &Tokens) -> Result<Tokens, Problem> {
    if tokens.fresh() {
        Ok(tokens.clone())
    } else if !tokens.refresh_token.is_empty() {
        refresh(creds, &tokens.refresh_token)
    } else {
        Err(Problem::SessionExpired)
    }
}

// ── Drive v3 client ──────────────────────────────────────────────────────────

/// The signed-in account's email address (confirms the connection).
pub fn account_email(access_token: &str) -> Result<String, Problem> {
    let body = get_auth(ABOUT_URL, access_token)?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(bad_reply)?;
    Ok(v["user"]["emailAddress"].as_str().unwrap_or("unknown").to_string())
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DriveFile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified: String,
}

/// List the user's PDF files (most-recently-modified first).
pub fn list_pdfs(access_token: &str) -> Result<Vec<DriveFile>, Problem> {
    let url = "https://www.googleapis.com/drive/v3/files\
        ?q=mimeType%3D%27application%2Fpdf%27%20and%20trashed%3Dfalse\
        &fields=files(id,name,size,modifiedTime)&pageSize=200&orderBy=modifiedTime%20desc";
    let body = get_auth(url, access_token)?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(bad_reply)?;
    let files = v["files"].as_array().map(|a| {
        a.iter().map(|f| DriveFile {
            id: f["id"].as_str().unwrap_or_default().to_string(),
            name: f["name"].as_str().unwrap_or_default().to_string(),
            size: f["size"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0),
            modified: f["modifiedTime"].as_str().unwrap_or_default().to_string(),
        }).collect()
    }).unwrap_or_default();
    Ok(files)
}

/// Download a file's bytes to `dest`, creating parent directories as needed.
pub fn download(access_token: &str, id: &str, dest: &Path) -> Result<(), Problem> {
    let url = format!("https://www.googleapis.com/drive/v3/files/{id}?alt=media");
    let r = ureq::get(&url).set("Authorization", &format!("Bearer {access_token}")).call().map_err(http_problem)?;
    let mut buf = Vec::new();
    r.into_reader().read_to_end(&mut buf).map_err(|e| {
        log("download cut off", e);
        Problem::Offline
    })?;
    if let Some(p) = dest.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    std::fs::write(dest, buf).map_err(|e| {
        log("cache write", e);
        Problem::SaveFailed
    })
}

// ── UI-facing async state ────────────────────────────────────────────────────

pub enum Status {
    Disconnected,
    Connecting,
    Connected(String), // account email
    Error(Problem),
}

/// Result of a background job the UI is waiting on.
enum Job {
    Connected(Tokens, String),
    ConnectFailed(Problem),
    Listed(Vec<DriveFile>),
    ListFailed(Problem),
}

pub struct DriveState {
    pub status: Status,
    creds: Option<Credentials>,
    tokens: Option<Tokens>,
    rx: Option<Receiver<Job>>,
    /// Silent background refresh of the signed-in account name; never flips the
    /// connection to an error state if it fails.
    account_rx: Option<Receiver<(Tokens, String)>>,
    download_rx: Option<Receiver<Result<(DriveFile, PathBuf), Problem>>>,
    /// Filename currently downloading (drives the loading overlay).
    pub downloading: Option<String>,
    /// A finished download the UI should now open in the reader.
    pub just_downloaded: Option<(DriveFile, PathBuf)>,
    pub files: Vec<DriveFile>,
    /// Recently opened Drive documents, most-recent first (quick access).
    pub recents: Vec<DriveFile>,
    pub browsing: bool,
    /// Why the document list couldn't be loaded (shown in the picker).
    pub list_problem: Option<Problem>,
    /// A failure the UI should show once as a notification.
    pub notice: Option<Problem>,
    /// The consent page of a sign-in in progress, so it can be copied.
    pub sign_in_url: Option<String>,
    /// A sign-in just finished: the UI comes forward and shows the files.
    pub just_connected: bool,
}

impl DriveState {
    pub fn new() -> Self {
        let creds = Credentials::load();
        let tokens = Tokens::load();
        let status = match (&creds, &tokens) {
            (None, _) => Status::Error(Problem::NotSetUp),
            (Some(_), Some(t)) if !t.email.is_empty() => Status::Connected(t.email.clone()),
            (Some(_), Some(_)) => Status::Connected("Google Drive".into()),
            (Some(_), None) => Status::Disconnected,
        };
        let recents = std::fs::read_to_string(recents_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut s = Self {
            status,
            creds,
            tokens,
            rx: None,
            account_rx: None,
            download_rx: None,
            downloading: None,
            just_downloaded: None,
            files: Vec::new(),
            recents,
            browsing: false,
            list_problem: None,
            notice: None,
            sign_in_url: None,
            just_connected: false,
        };
        // Confirm the real account name in the background when we have a session.
        if s.creds.is_some() && s.tokens.is_some() {
            s.refresh_account();
        }
        s
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.status, Status::Connecting) || self.rx.is_some()
    }

    /// True when no OAuth client credentials are configured on this machine.
    pub fn needs_credentials(&self) -> bool {
        self.creds.is_none()
    }

    /// Whether a frame should be scheduled to pick up pending background work.
    pub fn wants_repaint(&self) -> bool {
        self.rx.is_some() || self.account_rx.is_some() || self.download_rx.is_some()
    }

    /// Refresh the signed-in account name without disturbing the connection
    /// status on failure (offline / API disabled just leaves the cached name).
    fn refresh_account(&mut self) {
        let (Some(creds), Some(tokens)) = (self.creds.clone(), self.tokens.clone()) else {
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        self.account_rx = Some(rx);
        std::thread::spawn(move || {
            if let Ok((t, email)) = ensure(&creds, &tokens).and_then(|t| account_email(&t.access_token).map(|e| (t, e))) {
                let _ = tx.send((t, email));
            }
        });
    }

    /// Start the sign-in: `open` gets the consent page's address (to open it
    /// in a browser, or copy it), then a background thread waits for Google
    /// to send the browser back.
    pub fn connect(&mut self, open: impl FnOnce(&str)) {
        let Some(creds) = self.creds.clone() else {
            self.status = Status::Error(Problem::NotSetUp);
            return;
        };
        let pending = match begin(&creds) {
            Ok(p) => p,
            Err(e) => {
                self.status = Status::Error(e);
                return;
            }
        };
        open(&pending.url);
        self.sign_in_url = Some(pending.url.clone());
        self.status = Status::Connecting;
        let (tx, rx) = std::sync::mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let job = match finish(&creds, pending).and_then(|t| account_email(&t.access_token).map(|e| (t, e))) {
                Ok((t, email)) => Job::Connected(t, email),
                Err(e) => Job::ConnectFailed(e),
            };
            let _ = tx.send(job);
        });
    }

    /// Fetch the user's PDFs on a background thread.
    pub fn browse(&mut self) {
        let (Some(creds), Some(tokens)) = (self.creds.clone(), self.tokens.clone()) else {
            self.status = Status::Error(Problem::SessionExpired);
            return;
        };
        self.browsing = true;
        self.list_problem = None;
        let (tx, rx) = std::sync::mpsc::channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let job = match ensure(&creds, &tokens).and_then(|t| list_pdfs(&t.access_token)) {
                Ok(files) => Job::Listed(files),
                Err(e) => Job::ListFailed(e),
            };
            let _ = tx.send(job);
        });
    }

    /// Cancel a pending connect/browse that is stuck (e.g. the browser was
    /// closed without completing), returning the control to a usable state.
    pub fn cancel(&mut self) {
        self.rx = None;
        self.browsing = false;
        self.sign_in_url = None;
        self.status = match &self.tokens {
            Some(t) if !t.email.is_empty() => Status::Connected(t.email.clone()),
            Some(_) => Status::Connected("Google Drive".into()),
            None => Status::Disconnected,
        };
    }

    /// Sign out: forget the saved tokens so the next connect starts fresh.
    /// The cached account email is dropped too, so the logo greys out.
    pub fn disconnect(&mut self) {
        let _ = std::fs::remove_file(tokens_path());
        self.tokens = None;
        self.files.clear();
        self.rx = None;
        self.account_rx = None;
        self.browsing = false;
        self.sign_in_url = None;
        self.list_problem = None;
        self.status = Status::Disconnected;
    }

    /// Record a document as recently opened (front of the list, capped, saved).
    pub fn note_opened(&mut self, file: &DriveFile) {
        self.recents.retain(|f| f.id != file.id);
        self.recents.insert(0, file.clone());
        self.recents.truncate(8);
        if let Some(p) = recents_path().parent() {
            let _ = std::fs::create_dir_all(p);
        }
        if let Ok(s) = serde_json::to_string_pretty(&self.recents) {
            let _ = std::fs::write(recents_path(), s);
        }
    }

    /// Begin downloading a document on a background thread (shows the loading
    /// overlay). When done, [`poll`] sets `just_downloaded` for the UI to open.
    pub fn start_download(&mut self, file: DriveFile) {
        let (Some(creds), Some(tokens)) = (self.creds.clone(), self.tokens.clone()) else {
            self.status = Status::Error(Problem::SessionExpired);
            return;
        };
        self.downloading = Some(file.name.clone());
        self.browsing = false;
        let (tx, rx) = std::sync::mpsc::channel();
        self.download_rx = Some(rx);
        std::thread::spawn(move || {
            let res = ensure(&creds, &tokens).and_then(|t| {
                let dest = cache_dir().join(format!("{}.pdf", file.id));
                if dest.exists() {
                    Ok(dest)
                } else {
                    download(&t.access_token, &file.id, &dest).map(|_| dest)
                }
            });
            let _ = tx.send(res.map(|p| (file, p)));
        });
    }

    /// Download a chosen file to the cache and return its local path.
    pub fn fetch_to_cache(&self, file: &DriveFile) -> Result<PathBuf, Problem> {
        let (creds, tokens) = (
            self.creds.as_ref().ok_or(Problem::NotSetUp)?,
            self.tokens.as_ref().ok_or(Problem::SessionExpired)?,
        );
        let tok = ensure(creds, tokens)?;
        let dest = cache_dir().join(format!("{}.pdf", file.id));
        if !dest.exists() {
            download(&tok.access_token, &file.id, &dest)?;
        }
        Ok(dest)
    }

    /// Record a failure while signed in. An expired session signs out (the
    /// next connect starts fresh); anything else keeps the connection.
    pub fn fail(&mut self, e: Problem) {
        if e == Problem::SessionExpired {
            let _ = std::fs::remove_file(tokens_path());
            self.tokens = None;
            self.files.clear();
            self.status = Status::Error(e);
        }
        self.list_problem = Some(e);
    }

    /// Poll for completed background work; call once per frame.
    pub fn poll(&mut self) {
        if let Some(rx) = &self.rx {
            if let Ok(job) = rx.try_recv() {
                self.rx = None;
                match job {
                    Job::Connected(mut t, email) => {
                        t.email = email.clone();
                        t.save();
                        self.tokens = Some(t);
                        self.sign_in_url = None;
                        self.status = Status::Connected(email);
                        self.just_connected = true;
                    }
                    Job::ConnectFailed(e) => {
                        self.sign_in_url = None;
                        self.status = Status::Error(e);
                    }
                    Job::Listed(files) => self.files = files,
                    Job::ListFailed(e) => self.fail(e),
                }
            }
        }
        // Finished document download → hand it to the UI to open.
        if let Some(rx) = &self.download_rx {
            if let Ok(res) = rx.try_recv() {
                self.download_rx = None;
                self.downloading = None;
                match res {
                    Ok(done) => self.just_downloaded = Some(done),
                    Err(e) => {
                        self.notice = Some(e);
                        self.fail(e);
                    }
                }
            }
        }
        // Silent account-name refresh: update the display, never error out.
        if let Some(rx) = &self.account_rx {
            match rx.try_recv() {
                Ok((mut t, email)) => {
                    self.account_rx = None;
                    t.email = email.clone();
                    t.save();
                    self.tokens = Some(t);
                    self.status = Status::Connected(email);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.account_rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }
}

// ── HTTP / encoding helpers ──────────────────────────────────────────────────

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
fn b64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn post_form(url: &str, fields: &[(&str, &str)]) -> Result<String, Problem> {
    let r = ureq::post(url).send_form(fields).map_err(http_problem)?;
    r.into_string().map_err(|e| {
        log("reply cut off", e);
        Problem::Offline
    })
}
fn get_auth(url: &str, token: &str) -> Result<String, Problem> {
    let r = ureq::get(url).set("Authorization", &format!("Bearer {token}")).call().map_err(http_problem)?;
    r.into_string().map_err(|e| {
        log("reply cut off", e);
        Problem::Offline
    })
}

/// Block until the browser hits the loopback redirect, then return the `code`.
/// Times out so a consent that is abandoned (blocked app, closed tab) never
/// leaves the connect flow — and the UI control — stuck forever.
fn wait_for_code(listener: &TcpListener) -> Result<String, Problem> {
    listener.set_nonblocking(true).ok();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() > deadline {
                    return Err(Problem::SignInTimedOut);
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            Err(e) => return Err(bad_reply(e)),
        }
    };
    stream.set_nonblocking(false).ok();
    let mut buf = [0u8; 8192];
    let n = stream.read(&mut buf).map_err(bad_reply)?;
    let req = String::from_utf8_lossy(&buf[..n]);
    let path = req.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("");
    let query = path.splitn(2, '?').nth(1).unwrap_or("");

    let (mut code, mut err) = (None, None);
    for kv in query.split('&') {
        let mut it = kv.splitn(2, '=');
        match (it.next(), it.next()) {
            (Some("code"), Some(v)) => code = Some(dec(v)),
            (Some("error"), Some(v)) => err = Some(dec(v)),
            _ => {}
        }
    }

    let ok = code.is_some();
    let (title, line) = if ok {
        ("Connected to Google Drive", "You can go back to Folio.")
    } else {
        ("Not connected", "Go back to Folio to try again.")
    };
    // On a phone, a button that switches back to the app.
    let back = if cfg!(target_os = "android") {
        "<p><a href='intent:#Intent;action=android.intent.action.MAIN;category=android.intent.category.LAUNCHER;package=com.folio.pdf;end' \
         style='display:inline-block;margin-top:1.5em;padding:.8em 2em;border-radius:10px;background:#d8a53a;color:#111;text-decoration:none;font-weight:600'>Back to Folio</a></p>"
    } else {
        ""
    };
    let html = format!(
        "<!doctype html><html><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'>\
         <title>Folio</title></head><body style='font-family:system-ui,sans-serif;text-align:center;margin:5em 1.5em;color:#222'>\
         <h2 style='font-weight:600'>{title}</h2><p style='color:#666'>{line}</p>{back}</body></html>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    code.ok_or_else(|| match err.as_deref() {
        Some("access_denied") => Problem::SignInCancelled,
        Some(e) => {
            log("sign-in refused", e);
            Problem::SignInFailed
        }
        None => Problem::SignInFailed,
    })
}

/// Percent-encode for query components (RFC 3986 unreserved set kept literal).
fn enc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}
/// Minimal percent-decoding for the redirect query.
fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                Ok(h) => { out.push(h); i += 3; }
                Err(_) => { out.push(b'%'); i += 1; }
            },
            b'+' => { out.push(b' '); i += 1; }
            c => { out.push(c); i += 1; }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
