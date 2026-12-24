//! Folio's own file browser, used where there is no native file dialog
//! (Android) to open PDFs or add them to the library.

use super::*;
use std::path::{Path, PathBuf};

/// What the chosen files are for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum PickFor {
    /// Open one PDF in the reader.
    Open,
    /// Add any number of PDFs to the library.
    Add,
    /// Pick a library file (.json) to merge in.
    Import,
    /// Files for a PDF Lab tool: these extensions, one or several.
    Lab { exts: &'static [&'static str], many: bool },
}

impl PickFor {
    /// Several files are picked, then confirmed at the foot.
    fn multi(self) -> bool {
        matches!(self, PickFor::Add | PickFor::Lab { many: true, .. })
    }
}

struct Entry {
    name: String,
    path: PathBuf,
    dir: bool,
    size: u64,
}

pub(super) struct FileBrowser {
    pub(super) mode: PickFor,
    dir: PathBuf,
    entries: Vec<Entry>,
    /// Could not list `dir` (usually: file access not granted yet).
    error: Option<String>,
    selected: Vec<PathBuf>,
    /// When the folder was last listed (re-listed when returning from the
    /// permission screen).
    listed_at: f64,
}

impl FileBrowser {
    pub(super) fn new(mode: PickFor) -> Self {
        let start = platform::quick_places().first().map(|(_, p)| p.clone()).unwrap_or_else(platform::storage_root);
        let mut b = Self { mode, dir: start, entries: Vec::new(), error: None, selected: Vec::new(), listed_at: 0.0 };
        b.list();
        b
    }

    fn list(&mut self) {
        self.entries.clear();
        self.error = None;
        // Without "All files access" Android still lists a folder but hides
        // other apps' files, which would look like an empty folder.
        if !platform::has_file_access() {
            self.error = Some(tr("Folio can't see your files yet").into());
            return;
        }
        match std::fs::read_dir(&self.dir) {
            Ok(rd) => {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') {
                        continue;
                    }
                    let path = e.path();
                    let meta = std::fs::metadata(&path).ok();
                    let dir = meta.as_ref().is_some_and(|m| m.is_dir());
                    let ext = path.extension().and_then(|x| x.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
                    let pdf = match self.mode {
                        PickFor::Import => ext == "json",
                        PickFor::Lab { exts, .. } => exts.contains(&ext.as_str()),
                        _ => crate::doc::supported(&path),
                    };
                    if dir || pdf {
                        self.entries.push(Entry { name, path, dir, size: meta.map_or(0, |m| m.len()) });
                    }
                }
                self.entries.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn go(&mut self, dir: PathBuf) {
        self.dir = dir;
        self.list();
    }

    /// On Android, folders above shared storage can't be read, so stop there.
    fn can_go_up(&self) -> bool {
        if cfg!(target_os = "android") {
            let root = platform::storage_root();
            self.dir != root && self.dir.starts_with(&root)
        } else {
            self.dir.parent().is_some()
        }
    }
}

/// The result of one frame of the browser.
enum Outcome {
    Stay,
    Cancel,
    Done(Vec<PathBuf>),
}

impl Folio {
    /// Draw the file browser if it is open, and act on the user's choice.
    pub(super) fn ui_browser(&mut self, ctx: &egui::Context) {
        let Some(mut b) = self.browser.take() else { return };
        let pal = self.pal;
        let now = ctx.input(|i| i.time);
        // Coming back from the system's permission screen: list again.
        if b.error.is_some() && now - b.listed_at > 1.0 {
            b.listed_at = now;
            b.list();
            if b.error.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }

        let mobile = self.mobile;
        let screen = if mobile { self.safe_rect(ctx) } else { ctx.screen_rect() };
        // Full screen on a phone; a large centred sheet on a desktop.
        let rect = if mobile {
            screen
        } else {
            Rect::from_center_size(screen.center(), Vec2::new(screen.width().min(620.0), screen.height().min(720.0) - 40.0))
        };
        if !mobile && backdrop(ctx, "browser-backdrop") {
            return; // clicking outside cancels
        }
        let back = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut outcome = Outcome::Stay;

        egui::Area::new(egui::Id::new("file-browser"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.bg)
                    .corner_radius(if mobile { CornerRadius::ZERO } else { CornerRadius::same(12) })
                    .stroke(if mobile { Stroke::NONE } else { Stroke::new(1.0_f32, pal.border) })
                    .show(ui, |ui| {
                        ui.set_min_size(rect.size());
                        ui.set_max_size(rect.size());
                        ui.spacing_mut().item_spacing.y = 0.0;

                        // ── Header: back/up, title, close ───────────────────
                        let (bar, _) = ui.allocate_exact_size(Vec2::new(rect.width(), 56.0), Sense::hover());
                        ui.painter().rect_filled(bar, CornerRadius::ZERO, pal.panel);
                        let up_rect = Rect::from_min_size(bar.min + Vec2::new(8.0, 8.0), Vec2::splat(40.0));
                        let up = ui.interact(up_rect, egui::Id::new("fb-up"), Sense::click());
                        let can_up = b.can_go_up();
                        if up.hovered() && can_up {
                            ui.painter().rect_filled(up_rect, CornerRadius::same(20), pal.card_hov);
                        }
                        icon::draw(ui.painter(), Icon::Back, up_rect.shrink(9.0), if can_up { pal.txt } else { pal.txt_dim.gamma_multiply(0.4) });
                        if up.clicked() && can_up {
                            if let Some(p) = b.dir.parent() {
                                b.go(p.to_path_buf());
                            }
                        }
                        let title = match b.mode {
                            PickFor::Open => tr("Open a document"),
                            PickFor::Add => tr("Add documents"),
                            PickFor::Import => tr("Import library"),
                            PickFor::Lab { many, .. } => if many { tr("Choose files") } else { tr("Choose a file") },
                        };
                        ui.painter().text(Pos2::new(up_rect.right() + 8.0, bar.top() + 18.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(16.0), pal.txt);
                        let place = display_dir(&b.dir);
                        let font = egui::FontId::proportional(11.5);
                        let shown = fit_text(ui.painter(), &place, &font, bar.width() - 130.0);
                        ui.painter().text(Pos2::new(up_rect.right() + 8.0, bar.top() + 38.0), egui::Align2::LEFT_CENTER, shown, font, pal.txt_dim);
                        let close_rect = Rect::from_min_size(Pos2::new(bar.right() - 48.0, bar.top() + 8.0), Vec2::splat(40.0));
                        let close = ui.interact(close_rect, egui::Id::new("fb-close"), Sense::click());
                        if close.hovered() {
                            ui.painter().rect_filled(close_rect, CornerRadius::same(20), pal.card_hov);
                        }
                        icon::draw(ui.painter(), Icon::Close, close_rect.shrink(10.0), pal.txt);
                        if close.clicked() {
                            outcome = Outcome::Cancel;
                        }

                        // ── Quick places ────────────────────────────────────
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.add_space(12.0);
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for (label, path) in platform::quick_places() {
                                let active = b.dir == path;
                                if chip(ui, &pal, label, active, None).clicked() {
                                    b.go(path);
                                }
                            }
                        });
                        ui.add_space(10.0);

                        let footer_h = if b.mode.multi() { 68.0 } else { 0.0 };
                        let list_h = (ui.available_height() - footer_h).max(60.0);

                        // ── No access yet ───────────────────────────────────
                        if let Some(err) = &b.error {
                            ui.allocate_ui(Vec2::new(rect.width(), list_h), |ui| {
                                ui.add_space(50.0);
                                ui.vertical_centered(|ui| {
                                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                                    icon::draw(ui.painter(), Icon::Folder, ir, pal.txt_dim.gamma_multiply(0.6));
                                    ui.add_space(12.0);
                                    if platform::has_file_access() {
                                        ui.label(egui::RichText::new(tr("Can't open this folder")).color(pal.txt).size(15.0));
                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new(err).color(pal.txt_dim).size(12.0));
                                    } else {
                                        ui.label(egui::RichText::new(tr("Let Folio see your documents")).color(pal.txt).size(16.0));
                                        ui.add_space(6.0);
                                        ui.add_sized(
                                            Vec2::new((rect.width() - 60.0).min(340.0), 40.0),
                                            egui::Label::new(
                                                egui::RichText::new(tr("Folio needs file access to open your documents."))
                                                    .color(pal.txt_dim)
                                                    .size(12.5),
                                            )
                                            .wrap(),
                                        );
                                        ui.add_space(16.0);
                                        if mobile::wide_button(ui, &pal, None, tr("Allow access"), pal.accent, pal.on_accent, Vec2::new(220.0, 48.0), true).clicked() {
                                            platform::request_file_access();
                                        }
                                    }
                                });
                            });
                        } else {
                            // ── Folder listing ──────────────────────────────
                            egui::ScrollArea::vertical().id_salt(("fb-list", &b.dir)).max_height(list_h).auto_shrink([false, false]).show(ui, |ui| {
                                if b.entries.is_empty() {
                                    ui.add_space(40.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(egui::RichText::new(tr("Nothing here")).color(pal.txt_dim).size(13.0));
                                    });
                                }
                                let mut go_to = None;
                                let mut pick = None;
                                for e in &b.entries {
                                    let (row, resp) = ui.allocate_exact_size(Vec2::new(rect.width(), 56.0), Sense::click());
                                    let p = ui.painter();
                                    let selected = b.selected.contains(&e.path);
                                    if selected {
                                        p.rect_filled(row, CornerRadius::ZERO, pal.accent.gamma_multiply(0.14));
                                    } else if resp.hovered() || resp.is_pointer_button_down_on() {
                                        p.rect_filled(row, CornerRadius::ZERO, pal.card_hov.gamma_multiply(0.7));
                                    }
                                    let ic_rect = Rect::from_center_size(Pos2::new(row.left() + 34.0, row.center().y), Vec2::splat(24.0));
                                    icon::draw(p, if e.dir { Icon::Folder } else { Icon::File }, ic_rect, if e.dir { pal.accent } else { pal.txt_dim });
                                    let x = row.left() + 62.0;
                                    let right_pad = if b.mode.multi() && !e.dir { 56.0 } else { 20.0 };
                                    let font = egui::FontId::proportional(14.5);
                                    let name = fit_text(p, &e.name, &font, row.right() - x - right_pad);
                                    if e.dir {
                                        p.text(Pos2::new(x, row.center().y), egui::Align2::LEFT_CENTER, name, font, pal.txt);
                                    } else {
                                        p.text(Pos2::new(x, row.center().y - 9.0), egui::Align2::LEFT_CENTER, name, font, pal.txt);
                                        p.text(Pos2::new(x, row.center().y + 11.0), egui::Align2::LEFT_CENTER, human_size(e.size), egui::FontId::proportional(11.5), pal.txt_dim);
                                    }
                                    if b.mode.multi() && !e.dir {
                                        let c = Pos2::new(row.right() - 32.0, row.center().y);
                                        if selected {
                                            p.circle_filled(c, 11.0, pal.accent);
                                            icon::draw(p, Icon::Success, Rect::from_center_size(c, Vec2::splat(22.0)), pal.on_accent);
                                        } else {
                                            p.circle_stroke(c, 11.0, Stroke::new(1.5_f32, pal.txt_dim));
                                        }
                                    }
                                    p.hline(row.x_range().shrink(16.0), row.bottom() - 0.5, Stroke::new(1.0_f32, pal.border.gamma_multiply(0.5)));
                                    if resp.clicked() {
                                        if e.dir {
                                            go_to = Some(e.path.clone());
                                        } else {
                                            pick = Some(e.path.clone());
                                        }
                                    }
                                }
                                if let Some(d) = go_to {
                                    b.go(d);
                                }
                                if let Some(f) = pick {
                                    match b.mode {
                                        PickFor::Open | PickFor::Import | PickFor::Lab { many: false, .. } => outcome = Outcome::Done(vec![f]),
                                        PickFor::Add | PickFor::Lab { many: true, .. } => {
                                            if let Some(i) = b.selected.iter().position(|x| x == &f) {
                                                b.selected.remove(i);
                                            } else {
                                                b.selected.push(f);
                                            }
                                        }
                                    }
                                }
                            });
                        }

                        // ── Footer (Add): confirm the selection ─────────────
                        if b.mode.multi() {
                            let (foot, _) = ui.allocate_exact_size(Vec2::new(rect.width(), footer_h), Sense::hover());
                            ui.painter().rect_filled(foot, CornerRadius::ZERO, pal.panel);
                            let n = b.selected.len();
                            let label = match n {
                                n if b.mode != PickFor::Add => if n == 0 { tr("Pick the files").to_string() } else { trf!("Use {n} files", n = n) },
                                0 => tr("Pick documents to add").to_string(),
                                1 => tr("Add 1 document").to_string(),
                                n => trf!("Add {n} documents", n = n),
                            };
                            let btn_rect = foot.shrink2(Vec2::new(16.0, 12.0));
                            let resp = ui.interact(btn_rect, egui::Id::new("fb-add"), if n > 0 { Sense::click() } else { Sense::hover() });
                            let fill = if n > 0 { pal.accent } else { pal.card };
                            ui.painter().rect_filled(btn_rect, CornerRadius::same(22), fill);
                            ui.painter().text(
                                btn_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                label,
                                egui::FontId::proportional(15.0),
                                if n > 0 { pal.on_accent } else { pal.txt_dim },
                            );
                            if resp.clicked() {
                                outcome = Outcome::Done(std::mem::take(&mut b.selected));
                            }
                        }
                    });
            });

        if back && matches!(outcome, Outcome::Stay) {
            // Back goes up a folder, and closes the browser at the top.
            if b.can_go_up() && b.error.is_none() {
                if let Some(p) = b.dir.parent() {
                    b.go(p.to_path_buf());
                }
            } else {
                outcome = Outcome::Cancel;
            }
        }
        match outcome {
            Outcome::Stay => self.browser = Some(b),
            Outcome::Cancel => {}
            Outcome::Done(files) => match b.mode {
                PickFor::Open => {
                    if let Some(f) = files.into_iter().next() {
                        self.open_path(ctx, f);
                    }
                }
                PickFor::Import => {
                    if let Some(f) = files.into_iter().next() {
                        self.import_library(ctx, &f);
                    }
                }
                PickFor::Lab { .. } => self.lab_add_files(ctx, files),
                PickFor::Add => {
                    let n = files.len();
                    self.add_pdfs(ctx, files);
                    self.notify(ctx, ToastKind::Success, &if n == 1 { tr("1 document added").to_string() } else { trf!("{n} documents added", n = n) }, None);
                }
            },
        }
    }
}

/// A text tab used as a filter: the label, underlined when active. `color`
/// (a topic's or tag's) tints the active label and underline.
pub(super) fn chip(ui: &mut egui::Ui, pal: &Pal, label: &str, active: bool, color: Option<Color32>) -> egui::Response {
    // A long topic name is cut short (in full on hover), so one chip can't
    // take the whole strip.
    const MAX_TEXT: f32 = 200.0;
    let font = egui::FontId::proportional(14.0);
    let shown = fit_text(ui.painter(), label, &font, MAX_TEXT);
    let text_w = ui.painter().layout_no_wrap(shown.clone(), font.clone(), Color32::WHITE).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text_w + 20.0, 36.0), Sense::click());
    let resp = if shown != label { resp.on_hover_text(label) } else { resp };
    let p = ui.painter();
    let accent = color.unwrap_or(pal.accent);
    if resp.is_pointer_button_down_on() || (resp.hovered() && !active) {
        p.rect_filled(rect, CornerRadius::same(6), pal.card_hov.gamma_multiply(0.6));
    }
    p.text(rect.center() - Vec2::new(0.0, 1.0), egui::Align2::CENTER_CENTER, &shown, font, if active { accent } else { pal.txt_dim });
    if active {
        let line = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.bottom() - 3.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 0.5));
        p.rect_filled(line, CornerRadius::same(2), accent);
    }
    resp
}

/// A folder path as the user thinks of it ("Phone › Download › Books").
fn display_dir(dir: &Path) -> String {
    let root = platform::storage_root();
    match dir.strip_prefix(&root) {
        Ok(rest) => {
            let base = if cfg!(target_os = "android") { tr("Phone") } else { tr("Home") };
            std::iter::once(base.to_string())
                .chain(rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()))
                .collect::<Vec<_>>()
                .join(" › ")
        }
        Err(_) => dir.display().to_string(),
    }
}

fn human_size(n: u64) -> String {
    if n >= 1 << 20 {
        format!("{:.1} MB", n as f64 / (1u64 << 20) as f64)
    } else {
        format!("{} KB", (n / 1024).max(1))
    }
}
