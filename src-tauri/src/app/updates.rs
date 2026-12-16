//! Updates on screen: the check at startup, which happens before the library
//! shows (a newer Folio is offered first, and "Update and close" installs it
//! and closes), "Folio X is available" for a check that finishes later,
//! "ready, restart" once installed, and the Updates part of Settings. The
//! work itself is in `crate::update`.

use super::*;
use crate::update::{Release, State, Updater};

/// What the updater has shown or done this session.
#[derive(Default)]
pub(super) struct UpdateUi {
    /// The startup check has been started.
    pub checked: bool,
    /// The user asked for this (Check now, Update now): report failures.
    pub asked: bool,
    /// "Available" or "ready" was answered with Later.
    pub dismissed: Option<String>,
    /// An automatic install was started for this version.
    pub auto_started: Option<String>,
    /// A failure already reported.
    pub reported: bool,
    /// Where the startup screen is.
    pub gate: Gate,
}

/// The update screen shown before the app, at startup.
#[derive(Default, Clone, PartialEq)]
pub(super) enum Gate {
    /// Not started yet.
    #[default]
    Start,
    /// Asking GitHub, since this time. Gives up quickly when offline.
    Checking(f64),
    /// A newer Folio: update, or go on.
    Offer,
    /// Downloading and putting it in place.
    Installing,
    /// Installed: Folio closes at this time.
    Closing(f64),
    /// The update failed.
    Failed(String),
    /// Gone: the app runs.
    Open,
}

/// Longest wait for the startup check before going on without it.
const GATE_WAIT_S: f64 = 2.5;
/// How long "installed, closing" shows before Folio closes.
const CLOSE_AFTER_S: f64 = 2.0;

impl Folio {
    /// Each frame: start the startup check, install by itself when asked
    /// to, and show the dialogs.
    pub(super) fn ui_updates(&mut self, ctx: &egui::Context) {
        // Screenshot runs stay offline, unless FOLIO_CHECK_UPDATES asks.
        let screenshot = std::env::var_os("FOLIO_SCREENSHOT").is_some() && std::env::var_os("FOLIO_CHECK_UPDATES").is_none();
        if !self.upd.checked && !screenshot && !self.data.no_update_check && ctx.input(|i| i.time) > 3.0 {
            self.upd.checked = true;
            self.updater.check(ctx);
        }
        let state = self.updater.state();
        match &state {
            State::Available(r) if self.data.auto_update && Updater::can_install(r) && self.upd.auto_started.as_deref() != Some(&r.version) => {
                self.upd.auto_started = Some(r.version.clone());
                self.updater.install(ctx, r.clone());
            }
            State::Failed(e) if self.upd.asked && !self.upd.reported => {
                self.upd.reported = true;
                self.notify(ctx, ToastKind::Error, tr("Couldn't update Folio"), Some(e.clone()));
            }
            _ => {}
        }
        // Settings shows the same, so no dialog over it.
        if self.settings_open || self.upd.dismissed.as_deref() == Some(version_of(&state)) {
            return;
        }
        match state {
            State::Available(r) if !self.data.auto_update || !Updater::can_install(&r) => self.update_available_dialog(ctx, r),
            State::Installed(r) => self.update_ready_dialog(ctx, r),
            _ => {}
        }
    }

    fn update_available_dialog(&mut self, ctx: &egui::Context, r: Release) {
        let pal = self.pal;
        let mut later = backdrop(ctx, "update-backdrop");
        later |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut go = false;
        let installs = Updater::can_install(&r);
        dialog(ctx, &pal, "update-available", |ui| {
            let detail = trf!("You have {v}.", v = env!("CARGO_PKG_VERSION"));
            dialog_header(ui, &pal, Icon::Export, pal.accent, &trf!("Folio {v} is available", v = r.version), Some(&detail));
            let primary = if installs { tr("Update now") } else { tr("Download") };
            let (ok, cancel) = dialog_buttons_labeled(ui, &pal, primary, tr("Later"));
            go |= ok;
            later |= cancel;
        });
        if go {
            self.update_now(ctx, r);
        } else if later {
            self.upd.dismissed = Some(r.version);
        }
    }

    fn update_ready_dialog(&mut self, ctx: &egui::Context, r: Release) {
        let pal = self.pal;
        let mut later = backdrop(ctx, "update-backdrop");
        later |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut restart = false;
        dialog(ctx, &pal, "update-ready", |ui| {
            dialog_header(ui, &pal, Icon::Success, Color32::from_rgb(0x4c, 0xb7, 0x82), &trf!("Folio {v} is installed", v = r.version), Some(tr("Restart Folio to use it. Otherwise it starts next time.")));
            let (ok, cancel) = dialog_buttons_labeled(ui, &pal, tr("Restart now"), tr("Later"));
            restart |= ok;
            later |= cancel;
        });
        if restart {
            self.restart_for_update(ctx);
        } else if later {
            self.upd.dismissed = Some(r.version);
        }
    }

    /// An update dialog is showing (for Back on a phone).
    pub(super) fn update_dialog_open(&self) -> bool {
        let s = self.updater.state();
        !self.settings_open
            && self.upd.dismissed.as_deref() != Some(version_of(&s))
            && match &s {
                State::Available(r) => !self.data.auto_update || !Updater::can_install(r),
                State::Installed(_) => true,
                _ => false,
            }
    }

    /// Install `r` here if Folio can, else open its download.
    pub(super) fn update_now(&mut self, ctx: &egui::Context, r: Release) {
        if Updater::can_install(&r) {
            self.upd.asked = true;
            self.upd.reported = false;
            self.updater.install(ctx, r);
            self.toast(ctx, tr("Downloading the update…"));
        } else {
            let url = r.asset.as_ref().map_or(r.page.clone(), |(_, u)| u.clone());
            platform::open_url(&url);
            self.upd.dismissed = Some(r.version);
        }
    }

    /// "Restart now": asked anywhere (Settings may be open in a document's
    /// window of its own), done by the main window, which closes Folio as a
    /// whole. See `do_restart`.
    pub(super) fn restart_for_update(&mut self, ctx: &egui::Context) {
        self.restart_pending = true;
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    /// Close Folio and start the new copy once it's closed, back where this
    /// one was: the window's place and size, the tabs (as always), and the
    /// documents in windows of their own.
    pub(super) fn do_restart(&mut self, ctx: &egui::Context) {
        if !std::mem::take(&mut self.restart_pending) {
            return;
        }
        let main = ctx.input(|i| i.raw.viewports.get(&egui::ViewportId::ROOT).cloned()).unwrap_or_default();
        let maximized = main.maximized.unwrap_or(false);
        let fullscreen = main.fullscreen.unwrap_or(false);
        // The place to come back to when neither maximised nor full screen.
        let rect = match (main.outer_rect, main.inner_rect) {
            (Some(o), Some(i)) if !maximized && !fullscreen => Some([o.min.x, o.min.y, i.width(), i.height()]),
            _ => None,
        };
        let back = crate::update::Comeback { rect, maximized, fullscreen, windows: self.window_docs() };
        self.remember_position();
        self.remember_windows();
        self.remember_tabs();
        self.save();
        if crate::update::restart_after_exit(back) {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        } else {
            self.notify(ctx, ToastKind::Error, tr("Couldn't restart Folio"), Some(tr("Close it and open it again.").to_string()));
        }
    }

    /// Restarted after an update: open again the documents that were in
    /// windows of their own, and bring the main window forward (the new
    /// copy was started by the old one, not by a click, and desktops keep
    /// such windows behind).
    pub(super) fn come_back(&mut self, ctx: &egui::Context) {
        for (id, path, name) in std::mem::take(&mut self.comeback_windows) {
            if std::path::Path::new(&path).is_file() && !self.tabs.iter().any(|t| t.id == id) {
                self.open_window(ctx, id, path, name);
            }
        }
        if self.comeback_focus < 2 {
            let t = ctx.input(|i| i.time);
            // Once the window shows, and once more when it has settled.
            if t > [0.2, 1.0][self.comeback_focus as usize] {
                self.comeback_focus += 1;
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// The Updates part of Settings.
    pub(super) fn ui_update_settings(&mut self, ui: &mut egui::Ui, mobile: bool) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let state = self.updater.state();
        let (line, color) = match &state {
            State::Idle => (trf!("Folio {v}", v = env!("CARGO_PKG_VERSION")), pal.txt),
            State::Checking => (tr("Checking for updates…").to_string(), pal.txt_dim),
            State::UpToDate => (trf!("Folio {v} is up to date", v = env!("CARGO_PKG_VERSION")), pal.txt),
            State::Available(r) => (trf!("Folio {v} is available", v = r.version), pal.accent),
            State::Installing(r) => (trf!("Installing Folio {v}…", v = r.version), pal.txt_dim),
            State::Installed(r) => (trf!("Folio {v} is installed. Restart to use it.", v = r.version), pal.accent),
            State::Failed(e) => (e.clone(), DANGER),
        };
        ui.add(egui::Label::new(egui::RichText::new(line).color(color).size(14.0)).wrap());
        let bh = if mobile { 46.0 } else { 34.0 };
        let (mut check, mut install, mut restart) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            match &state {
                State::Available(r) => {
                    let label = if Updater::can_install(r) { tr("Update now") } else { tr("Download") };
                    install = settings::button(ui, &pal, Icon::Export, label, bh).clicked();
                }
                State::Installed(_) => restart = settings::button(ui, &pal, Icon::Success, tr("Restart now"), bh).clicked(),
                State::Checking | State::Installing(_) => {}
                _ => check = settings::button(ui, &pal, Icon::Recent, tr("Check now"), bh).clicked(),
            }
        });
        let flip_check = settings::toggle(ui, &pal, tr("Check for updates"), Some(tr("When Folio starts")), !self.data.no_update_check);
        let auto_help = if cfg!(any(target_os = "linux", target_os = "windows")) {
            tr("Download and install new versions without asking")
        } else {
            tr("On this system updates are installed by hand")
        };
        let flip_auto = settings::toggle(ui, &pal, tr("Install updates automatically"), Some(auto_help), self.data.auto_update);
        if check {
            self.upd.asked = true;
            self.upd.reported = false;
            self.updater.check(&ctx);
        }
        if install {
            if let State::Available(r) = state.clone() {
                self.update_now(&ctx, r);
            }
        }
        if restart {
            self.restart_for_update(&ctx);
        }
        if flip_check {
            self.data.no_update_check = !self.data.no_update_check;
            self.save();
        }
        if flip_auto {
            self.data.auto_update = !self.data.auto_update;
            self.save();
            // Turned on with an update waiting: install it now.
            if self.data.auto_update {
                if let State::Available(r) = state {
                    if Updater::can_install(&r) {
                        self.update_now(&ctx, r);
                    }
                }
            }
        }
    }
}

impl Folio {
    /// The startup update screen. Returns true while it is showing (the app
    /// isn't drawn behind it).
    pub(super) fn ui_update_gate(&mut self, ctx: &egui::Context) -> bool {
        let now = ctx.input(|i| i.time);
        if self.upd.gate == Gate::Start {
            // Screenshot runs stay offline, unless FOLIO_CHECK_UPDATES asks.
            let screenshot = std::env::var_os("FOLIO_SCREENSHOT").is_some() && std::env::var_os("FOLIO_CHECK_UPDATES").is_none();
            if screenshot || self.data.no_update_check {
                self.upd.gate = Gate::Open;
            } else {
                self.upd.checked = true;
                self.updater.check(ctx);
                self.upd.gate = Gate::Checking(now);
            }
        }
        let state = self.updater.state();
        // Move along.
        match (&self.upd.gate, &state) {
            (Gate::Checking(_), State::Available(r)) => {
                if self.data.auto_update && Updater::can_install(r) {
                    self.updater.install(ctx, r.clone());
                    self.upd.auto_started = Some(r.version.clone());
                    self.upd.gate = Gate::Installing;
                } else {
                    self.upd.gate = Gate::Offer;
                }
            }
            // Still asking: wait a little, then go on (a late answer shows
            // as a dialog in the app instead).
            (Gate::Checking(since), State::Checking | State::Idle) if now - since < GATE_WAIT_S => {}
            (Gate::Checking(_), _) => self.upd.gate = Gate::Open,
            (Gate::Installing, State::Installed(_)) => {
                self.remember_position();
                self.save();
                self.upd.gate = Gate::Closing(now + CLOSE_AFTER_S);
            }
            (Gate::Installing, State::Failed(e)) => self.upd.gate = Gate::Failed(e.clone()),
            (Gate::Closing(at), _) if now >= *at => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
        if self.upd.gate == Gate::Open {
            return false;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));

        let pal = self.pal;
        let mobile = self.mobile;
        let bh = if mobile { 48.0 } else { 34.0 };
        let mut next: Option<Gate> = None;
        let mut update = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg)).show(ctx, |ui| {
            let w = (ui.available_width() - 40.0).clamp(200.0, 420.0);
            ui.add_space((ui.available_height() * 0.28).max(40.0));
            ui.vertical_centered(|ui| {
                ui.set_max_width(w);
                if let Some(tex) = &self.logo {
                    let h = 64.0;
                    ui.add(egui::Image::new((tex.id(), Vec2::new(h * tex.aspect_ratio(), h))).tint(pal.accent));
                    ui.add_space(22.0);
                }
                let title = |ui: &mut egui::Ui, t: &str| {
                    ui.add(egui::Label::new(egui::RichText::new(t).color(pal.txt).size(18.0).strong()).wrap());
                };
                let line = |ui: &mut egui::Ui, t: &str| {
                    ui.add(egui::Label::new(egui::RichText::new(t).color(pal.txt_dim).size(13.0)).wrap());
                };
                match (&self.upd.gate, &state) {
                    (Gate::Checking(_), _) => {
                        ui.spinner();
                        ui.add_space(8.0);
                        line(ui, tr("Checking for updates…"));
                    }
                    (Gate::Offer, State::Available(r)) => {
                        let installs = Updater::can_install(r);
                        title(ui, &trf!("Folio {v} is available", v = r.version));
                        ui.add_space(4.0);
                        line(ui, &trf!("You have {v}.", v = env!("CARGO_PKG_VERSION")));
                        line(ui, if installs { tr("Folio updates now and closes when it's done. Open it again to use the new version.") } else { tr("The download opens in your browser.") });
                        ui.add_space(20.0);
                        let primary = if installs { tr("Update and close") } else { tr("Download") };
                        let bw = ((w - 10.0) / 2.0).floor();
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.add_space(((ui.available_width() - 2.0 * bw - 10.0) / 2.0).max(0.0));
                            let b = egui::Button::new(egui::RichText::new(tr("Not now")).color(pal.txt).size(14.0)).fill(pal.card).corner_radius(CornerRadius::same(8));
                            if ui.add_sized(Vec2::new(bw, bh), b).clicked() {
                                self.upd.dismissed = Some(r.version.clone());
                                next = Some(Gate::Open);
                            }
                            let b = egui::Button::new(egui::RichText::new(primary).color(Color32::BLACK).size(14.0).strong()).fill(pal.accent).corner_radius(CornerRadius::same(8));
                            if ui.add_sized(Vec2::new(bw, bh), b).clicked() {
                                update = true;
                            }
                        });
                    }
                    (Gate::Installing, _) => {
                        let v = match &state {
                            State::Installing(r) | State::Available(r) => r.version.clone(),
                            _ => String::new(),
                        };
                        ui.spinner();
                        ui.add_space(8.0);
                        title(ui, &trf!("Installing Folio {v}…", v = v));
                        line(ui, tr("Downloading and putting it in place. Folio closes when it's done."));
                    }
                    (Gate::Closing(_), State::Installed(r)) => {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                        icon::draw(ui.painter(), Icon::Success, ir, Color32::from_rgb(0x4c, 0xb7, 0x82));
                        ui.add_space(8.0);
                        title(ui, &trf!("Folio {v} is installed", v = r.version));
                        line(ui, tr("Folio is closing. Open it again to use the new version."));
                    }
                    (Gate::Failed(e), _) => {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                        icon::draw(ui.painter(), Icon::Error, ir, DANGER);
                        ui.add_space(8.0);
                        title(ui, tr("Couldn't update Folio"));
                        line(ui, e);
                        ui.add_space(16.0);
                        let b = egui::Button::new(egui::RichText::new(tr("Continue to Folio")).color(pal.txt).size(14.0)).fill(pal.card).corner_radius(CornerRadius::same(8));
                        if ui.add_sized(Vec2::new(w.min(240.0), bh), b).clicked() {
                            next = Some(Gate::Open);
                        }
                    }
                    // The state moved on under us (another check): go on.
                    _ => next = Some(Gate::Open),
                }
            });
        });
        if update {
            if let State::Available(r) = state {
                if Updater::can_install(&r) {
                    self.upd.asked = true;
                    self.upd.reported = true; // shown here, not as a toast
                    self.updater.install(ctx, r);
                    next = Some(Gate::Installing);
                } else {
                    let url = r.asset.as_ref().map_or(r.page.clone(), |(_, u)| u.clone());
                    platform::open_url(&url);
                    self.upd.dismissed = Some(r.version);
                    next = Some(Gate::Open);
                }
            }
        }
        if let Some(g) = next {
            self.upd.gate = g;
        }
        true
    }
}

/// The version a state is about ("" when none).
fn version_of(s: &State) -> &str {
    match s {
        State::Available(r) | State::Installing(r) | State::Installed(r) => &r.version,
        _ => "",
    }
}

/// `dialog_buttons` with its own label for the dismiss button.
fn dialog_buttons_labeled(ui: &mut egui::Ui, pal: &Pal, primary: &str, other: &str) -> (bool, bool) {
    ui.add_space(16.0);
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let (mut ok, mut no) = (enter, false);
    if platform::is_mobile() {
        let w = ((ui.available_width() - 10.0) / 2.0).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let b = egui::Button::new(egui::RichText::new(other).color(pal.txt).size(16.0)).fill(pal.card).corner_radius(CornerRadius::same(12));
            no |= ui.add_sized(Vec2::new(w, 48.0), b).clicked();
            let b = egui::Button::new(egui::RichText::new(primary).color(pal.on_accent).size(16.0).strong()).fill(pal.accent).corner_radius(CornerRadius::same(12));
            ok |= ui.add_sized(Vec2::new(w, 48.0), b).clicked();
        });
        return (ok, no);
    }
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let b = egui::Button::new(egui::RichText::new(primary).color(pal.on_accent).strong()).fill(pal.accent).min_size(Vec2::new(96.0, 30.0)).corner_radius(CornerRadius::same(7));
        ok |= ui.add(b).clicked();
        let b = egui::Button::new(egui::RichText::new(other).color(pal.txt)).min_size(Vec2::new(84.0, 30.0)).corner_radius(CornerRadius::same(7));
        no |= ui.add(b).clicked();
    });
    (ok, no)
}
