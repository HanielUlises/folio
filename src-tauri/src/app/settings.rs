//! Settings: appearance, reading, library, Google Drive and about. A window
//! on a desktop, the whole screen on a phone.

use super::*;

/// Interface sizes offered, on top of the platform's own base size.
pub(super) const SCALES: [(f32, &str); 5] = [(0.9, "90%"), (1.0, "100%"), (1.15, "115%"), (1.3, "130%"), (1.5, "150%")];

/// Scroll speeds offered (desktop), as multipliers of the wheel's step.
const SPEEDS: [(&str, &str); 3] = [("slow", "Slow"), ("", "Normal"), ("fast", "Fast")];

impl Folio {
    /// Apply the interface size.
    pub(super) fn apply_scale(&self, ctx: &egui::Context) {
        ctx.set_zoom_factor(zoom_for(self.mobile, self.data.ui_scale));
    }

    /// How far a wheel notch scrolls, from the chosen speed.
    pub(super) fn scroll_speed(&self) -> f32 {
        match self.data.scroll_speed.as_str() {
            "slow" => SCROLL_SPEED * 0.6,
            "fast" => SCROLL_SPEED * 1.5,
            _ => SCROLL_SPEED,
        }
    }

    /// Write the whole library (documents, topics, tags, highlights) to a
    /// JSON file the user picks.
    pub(super) fn export_library(&mut self, ctx: &egui::Context) {
        if let Some(path) = platform::save_as("folio-library.json", "JSON", "json", None) {
            match serde_json::to_string_pretty(&self.data).map(|js| std::fs::write(&path, js)) {
                Ok(Ok(())) => {
                    // A native dialog already showed where it went.
                    if platform::builtin_picker() {
                        self.notify(ctx, ToastKind::Success, tr("Library exported"), Some(path.display().to_string()));
                    }
                }
                _ => self.notify(ctx, ToastKind::Error, tr("Export failed"), None),
            }
        }
    }

    pub(super) fn ui_settings(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let pal = self.pal;
        let mobile = self.mobile;
        let mut close = if mobile { false } else { backdrop(ctx, "settings-backdrop") };
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            close = true;
        }
        let safe = self.safe_rect(ctx);
        let size = if mobile {
            safe.size()
        } else {
            Vec2::new(560.0_f32.min(safe.width() - 40.0), (safe.height() - 80.0).clamp(260.0, 720.0))
        };

        // What was chosen this frame, applied after drawing.
        let mut theme: Option<&str> = None;
        let mut accent_key: Option<&str> = None;
        let mut lang: Option<&str> = None;
        let mut scale: Option<f32> = None;
        let mut tone: Option<Tone> = None;
        let mut speed: Option<&str> = None;
        let (mut flip_inertia, mut flip_confirm, mut flip_lever, mut flip_lever_page, mut flip_volume) = (false, false, false, false, false);
        let mut flip_trim = false;
        let (mut flip_book, mut flip_perf, mut flip_pan, mut flip_paper) = (false, false, false, false);
        let mut margins: Option<u8> = None;
        let (mut contents_folded, mut topics_az): (Option<bool>, Option<bool>) = (None, None);
        let (mut export, mut import, mut show_data, mut intro) = (false, false, false, false);
        #[cfg(feature = "drive")]
        let (mut drive_go, mut drive_off, mut copied) = (false, false, false);

        let t = mobile::appear(ctx, "settings", 0.2);
        let frame = egui::Frame::new()
            .fill(pal.panel)
            .stroke(if mobile { Stroke::NONE } else { Stroke::new(1.0_f32, pal.border) })
            .corner_radius(CornerRadius::same(if mobile { 0 } else { 12 }))
            .inner_margin(egui::Margin::symmetric(if mobile { 16 } else { 22 }, 16));
        egui::Area::new(egui::Id::new("settings"))
            .order(egui::Order::Foreground)
            .fixed_pos(safe.center() - size / 2.0 + Vec2::new(0.0, (1.0 - t) * 24.0))
            .show(ctx, |ui| {
                ui.set_opacity(t);
                frame.show(ui, |ui| {
                    let inner = size - Vec2::new(if mobile { 32.0 } else { 44.0 }, 32.0);
                    ui.set_width(inner.x);
                    ui.set_height(inner.y);
                    // Header: gear, title, close.
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                        icon::draw(ui.painter(), Icon::Settings, r.shrink(4.0), pal.accent);
                        ui.label(egui::RichText::new(tr("Settings")).color(pal.txt).size(19.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let s = if mobile { 44.0 } else { 30.0 };
                            if icon::button(ui, Icon::Close, s, pal.txt_dim, pal.card_hov).on_hover_text(tip("Close", "Esc")).clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;

                        section(ui, &pal, tr("Appearance"));
                        let cur = self.data.theme.as_str();
                        // Each choice seen as it looks, as in Getting started.
                        ui.label(egui::RichText::new(tr("Theme")).color(pal.txt).size(15.0));
                        let themes = Pal::themes();
                        let accent_now = self.data.accent.clone();
                        intro::tile_grid(ui, themes.len(), 3, 0.5, |ui, i, size| {
                            let (name, label) = themes[i];
                            if intro::tile(ui, &pal, size, cur == name, label, |p, r| intro::paint_theme(p, r, &Pal::themed(name, &accent_now))).clicked() && cur != name {
                                theme = Some(name);
                            }
                        });
                        ui.add_space(8.0);
                        accent_key = accent::choice(ui, &pal, Pal::is_dark(cur), &self.data.accent);
                        let cur_scale = if self.data.ui_scale > 0.0 { self.data.ui_scale } else { 1.0 };
                        let labels: Vec<&str> = SCALES.iter().map(|(_, l)| *l).collect();
                        if let Some(i) = choice(ui, &pal, tr("Interface size"), None, &labels, SCALES.iter().position(|(s, _)| (s - cur_scale).abs() < 0.01)) {
                            scale = Some(SCALES[i].0);
                        }
                        let codes = ["", "en", "es", "pt"];
                        let names: Vec<&str> = codes.iter().map(|c| lang_name(c)).collect();
                        if let Some(i) = choice(ui, &pal, tr("Language"), None, &names, codes.iter().position(|c| *c == self.data.lang)) {
                            lang = Some(codes[i]);
                        }
                        flip_perf = toggle(ui, &pal, tr("Performance mode"), Some(tr("No animations, for slower devices")), self.data.perf_mode);

                        section(ui, &pal, tr("Reading"));
                        ui.label(egui::RichText::new(tr("Page colour")).color(pal.txt).size(15.0));
                        let tones = [(Tone::Normal, tr("Normal")), (Tone::Sepia, tr("Sepia")), (Tone::Night, tr("Night"))];
                        let tone_now = self.tone;
                        intro::tile_row(ui, 3, 0.5, |ui, i, size| {
                            let (t, label) = tones[i];
                            if intro::tile(ui, &pal, size, tone_now == t, label, |p, r| intro::paint_tone(p, r, &pal, t)).clicked() && tone_now != t {
                                tone = Some(t);
                            }
                        });
                        ui.add_space(8.0);
                        // How new documents open: the little pages move as
                        // each layout does (standing still in performance mode).
                        ui.label(egui::RichText::new(tr("Pages")).color(pal.txt).size(15.0));
                        hint(ui, &pal, tr("How new documents open; each keeps its own from the reader"));
                        let reduced = super::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed);
                        let t = if reduced { 0.0 } else { ui.input(|i| i.time) as f32 };
                        if !reduced {
                            ui.ctx().request_repaint();
                        }
                        let paper = tone_now.paper();
                        let paper = Color32::from_rgb(paper[0], paper[1], paper[2]);
                        let ink = intro::tone_ink(tone_now);
                        let book_now = self.data.book;
                        intro::tile_row(ui, 2, 0.42, |ui, i, size| {
                            let (on, label) = if i == 0 { (!book_now, tr("Scroll down")) } else { (book_now, tr("Turn like a book")) };
                            if intro::tile(ui, &pal, size, on, label, |p, r| if i == 0 { intro::paint_scroll(p, r, &pal, paper, ink, t) } else { intro::paint_book(p, r, &pal, paper, ink, t) }).clicked() && !on {
                                flip_book = true;
                            }
                        });
                        ui.add_space(8.0);
                        if let Some(i) = choice(ui, &pal, tr("Book margins"), Some(tr("Space around the text of EPUB books")), &[tr("Normal"), tr("Narrow"), tr("Wide")], Some(self.data.epub_margins.min(2) as usize)) {
                            margins = Some(i as u8);
                        }
                        flip_paper = toggle(ui, &pal, tr("Books in the app's colours"), Some(tr("EPUB pages take the app's background and text instead of a paper page")), self.data.epub_app_paper);
                        if let Some(i) = choice(ui, &pal, tr("Contents"), Some(tr("How a document's table of contents opens")), &[tr("Fully expanded"), tr("Top level only")], Some(self.data.contents_folded as usize)) {
                            contents_folded = Some(i == 1);
                        }
                        if !mobile {
                            let labels: Vec<&str> = SPEEDS.iter().map(|(_, l)| tr(l)).collect();
                            if let Some(i) = choice(ui, &pal, tr("Scroll speed"), None, &labels, SPEEDS.iter().position(|(k, _)| *k == self.data.scroll_speed)) {
                                speed = Some(SPEEDS[i].0);
                            }
                            flip_inertia = toggle(ui, &pal, tr("Smooth scrolling"), None, !self.data.no_inertia);
                        }
                        if mobile {
                            flip_trim = toggle(ui, &pal, tr("Trim page margins"), Some(tr("In book layout, the text fills the screen")), !self.data.no_trim);
                            flip_pan = toggle(ui, &pal, tr("Keep pages centred"), Some(tr("Scrolling down never moves a zoomed-in page sideways; swipe sideways to see its edges")), !self.data.free_pan);
                        }
                        if crate::platform::is_phone() {
                            flip_volume = toggle(ui, &pal, tr("Volume buttons"), Some(tr("Turn the page while reading")), !self.data.no_volume_pages);
                        }
                        flip_lever = toggle(ui, &pal, tr("Scroll handle"), None, !self.data.no_lever);
                        if !self.data.no_lever {
                            flip_lever_page = toggle(ui, &pal, tr("Page number on the handle"), None, !self.data.no_lever_page);
                        }

                        section(ui, &pal, tr("Library"));
                        if let Some(i) = choice(ui, &pal, tr("Topic order"), None, &[tr("As arranged"), tr("A to Z")], Some(self.data.topics_az as usize)) {
                            topics_az = Some(i == 1);
                        }
                        flip_confirm = toggle(ui, &pal, tr("Ask before deleting"), None, !self.data.no_confirm);
                        ui.add_space(4.0);
                        let bh = if mobile { 46.0 } else { 34.0 };
                        ui.horizontal_wrapped(|ui| {
                            export = button(ui, &pal, Icon::Export, tr("Export library"), bh).clicked();
                            import = button(ui, &pal, Icon::Import, tr("Import library"), bh).clicked();
                            if !mobile {
                                show_data = button(ui, &pal, Icon::Open, tr("Data folder"), bh)
                                    .on_hover_text(crate::paths::data_dir().display().to_string())
                                    .clicked();
                            }
                        });
                        hint(ui, &pal, &library_counts(&self.data));

                        #[cfg(feature = "drive")]
                        {
                            use crate::drive::Status;
                            section(ui, &pal, "Google Drive");
                            let (line, connected) = match &self.drive.status {
                                Status::Connected(who) => (trf!("Connected as {who}", who = who), true),
                                Status::Connecting => (tr("Finish signing in in your browser.").to_string(), false),
                                Status::Error(_) if self.drive.needs_credentials() => (tr("Not set up on this device.").to_string(), false),
                                Status::Error(e) => (e.message().to_string(), false),
                                Status::Disconnected => (tr("Not connected.").to_string(), false),
                            };
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                                icon::draw_drive(ui.painter(), r.shrink(2.0), connected);
                                let font = egui::FontId::proportional(14.0);
                                let shown = fit_text(ui.painter(), &line, &font, ui.available_width());
                                let l = ui.label(egui::RichText::new(&shown).font(font).color(pal.txt));
                                if shown != line {
                                    l.on_hover_text(&line);
                                }
                            });
                            if self.drive.needs_credentials() {
                                hint(ui, &pal, &trf!("Add drive-credentials.json at {hint}", hint = crate::drive::credentials_hint()));
                            }
                            ui.horizontal_wrapped(|ui| {
                                let label = match &self.drive.status {
                                    Status::Connected(_) => tr("Browse Drive"),
                                    Status::Connecting => tr("Cancel"),
                                    _ => tr("Connect"),
                                };
                                drive_go = button(ui, &pal, Icon::Account, label, bh).clicked();
                                if matches!(self.drive.status, Status::Connecting) && !mobile {
                                    if let Some(url) = &self.drive.sign_in_url {
                                        if button(ui, &pal, Icon::Copy, tr("Copy link"), bh).on_hover_text(tr("Paste it in any browser to sign in")).clicked() {
                                            ui.ctx().copy_text(url.clone());
                                            copied = true;
                                        }
                                    }
                                }
                                if connected {
                                    drive_off = button(ui, &pal, Icon::Close, tr("Disconnect"), bh).clicked();
                                }
                            });
                        }

                        section(ui, &pal, tr("Updates"));
                        self.ui_update_settings(ui, mobile);

                        section(ui, &pal, tr("About"));
                        ui.label(egui::RichText::new(concat!("Folio ", env!("CARGO_PKG_VERSION"))).color(pal.txt).size(15.0));
                        hint(ui, &pal, tr("Free and open source, under the MIT licence."));
                        ui.add_space(6.0);
                        intro = button(ui, &pal, Icon::Info, tr("Getting started"), bh).on_hover_text(tr("Walk through the first choices again")).clicked();
                        ui.add_space(12.0);
                    });
                });
            });

        if let Some(name) = theme {
            self.set_theme(ctx, name);
        }
        if let Some(key) = accent_key {
            self.set_accent(ctx, key);
        }
        if let Some(code) = lang {
            self.set_lang(code);
        }
        if let Some(s) = scale {
            self.data.ui_scale = s;
            self.apply_scale(ctx);
            self.save();
        }
        if let Some(t) = tone {
            self.set_tone(t);
        }
        if let Some(s) = speed {
            self.data.scroll_speed = s.to_string();
            self.save();
        }
        // Only the default for documents not opened yet: each document
        // keeps its own layout, switched from the reader.
        if flip_book {
            self.data.book = !self.data.book;
            self.save();
        }
        if let Some(m) = margins {
            self.data.epub_margins = m;
            self.save();
        }
        if flip_paper {
            self.data.epub_app_paper = !self.data.epub_app_paper;
            self.save();
        }
        if flip_pan {
            self.data.free_pan = !self.data.free_pan;
            self.save();
        }
        if let Some(f) = contents_folded {
            self.data.contents_folded = f;
            // The open document follows at once.
            if let Some(r) = &mut self.reader {
                r.collapsed = if f { super::outline_branches(&r.outline) } else { HashSet::new() };
            }
            self.save();
        }
        if let Some(az) = topics_az {
            self.data.topics_az = az;
            self.save();
        }
        if flip_lever {
            self.data.no_lever = !self.data.no_lever;
            self.save();
        }
        if flip_trim {
            self.data.no_trim = !self.data.no_trim;
            self.save();
        }
        if flip_lever_page {
            self.data.no_lever_page = !self.data.no_lever_page;
            self.save();
        }
        if flip_volume {
            self.data.no_volume_pages = !self.data.no_volume_pages;
            self.save();
        }
        if flip_inertia {
            self.data.no_inertia = !self.data.no_inertia;
            self.save();
        }
        if flip_perf {
            self.data.perf_mode = !self.data.perf_mode;
            self.save();
        }
        if flip_confirm {
            self.data.no_confirm = !self.data.no_confirm;
            self.save();
        }
        if export {
            self.export_library(ctx);
        }
        if import {
            self.settings_open = false;
            self.import_dialog(ctx);
        }
        if intro {
            self.settings_open = false;
            self.open_intro();
        }
        if show_data {
            platform::open_url(&crate::paths::data_dir().display().to_string());
        }
        #[cfg(feature = "drive")]
        {
            if drive_off {
                self.drive.disconnect();
                self.toast(ctx, tr("Drive disconnected"));
            } else if drive_go {
                if matches!(self.drive.status, crate::drive::Status::Connected(_)) {
                    self.settings_open = false;
                }
                self.drive_click(ctx);
                // The profile chooser takes over from settings.
                if self.drive_chooser.is_some() {
                    self.settings_open = false;
                }
            }
            if copied {
                self.toast(ctx, tr("Link copied. Paste it in a browser."));
            }
        }
        if close {
            self.settings_open = false;
        }
    }
}

/// The whole interface's zoom: the user's size on top of the platform's own
/// (a phone starts a little larger, for fingers).
pub(super) fn zoom_for(mobile: bool, ui_scale: f32) -> f32 {
    let base = if mobile { 1.1 } else { 1.0 };
    let user = if ui_scale > 0.0 { ui_scale.clamp(0.75, 2.0) } else { 1.0 };
    base * user
}

/// A heading between groups of settings.
fn section(ui: &mut egui::Ui, pal: &Pal, label: &str) {
    ui.add_space(14.0);
    ui.label(egui::RichText::new(label.to_uppercase()).color(pal.txt_dim).size(11.5).strong());
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::ZERO, pal.border);
    ui.add_space(4.0);
}

/// A dim line of explanation that wraps.
fn hint(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(pal.txt_dim).size(12.5)).wrap());
}

/// A setting with a few options shown as tabs. Returns the one picked.
pub(super) fn choice(ui: &mut egui::Ui, pal: &Pal, label: &str, help: Option<&str>, options: &[&str], current: Option<usize>) -> Option<usize> {
    ui.label(egui::RichText::new(label).color(pal.txt).size(15.0));
    if let Some(h) = help {
        hint(ui, pal, h);
    }
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, o) in options.iter().enumerate() {
            if browser::chip(ui, pal, o, current == Some(i), None).clicked() && current != Some(i) {
                picked = Some(i);
            }
        }
    });
    ui.add_space(4.0);
    picked
}

/// An on/off setting: the label (and a hint) on the left, a tick on the
/// right. Returns true when tapped.
pub(super) fn toggle(ui: &mut egui::Ui, pal: &Pal, label: &str, help: Option<&str>, on: bool) -> bool {
    let w = ui.available_width();
    let font = egui::FontId::proportional(15.0);
    let hint_font = egui::FontId::proportional(12.5);
    let hint_g = help.map(|h| ui.painter().layout(h.to_string(), hint_font, pal.txt_dim, w - 60.0));
    let h = 26.0 + hint_g.as_ref().map_or(0.0, |g| g.size().y + 2.0) + 12.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h.max(44.0)), Sense::click());
    let p = ui.painter();
    if resp.hovered() || resp.is_pointer_button_down_on() {
        p.rect_filled(rect.expand2(Vec2::new(6.0, 0.0)), CornerRadius::same(8), pal.card_hov.gamma_multiply(0.6));
    }
    let text = fit_text(p, label, &font, w - 60.0);
    // Alone, the label lines up with the check; with help, it heads the block.
    if hint_g.is_some() {
        p.text(Pos2::new(rect.left(), rect.top() + 6.0), egui::Align2::LEFT_TOP, text, font, pal.txt);
    } else {
        p.text(Pos2::new(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, text, font, pal.txt);
    }
    if let Some(g) = hint_g {
        p.galley(Pos2::new(rect.left(), rect.top() + 30.0), g, pal.txt_dim);
    }
    let c = Pos2::new(rect.right() - 16.0, rect.center().y);
    if on {
        icon::draw(p, Icon::Success, Rect::from_center_size(c, Vec2::splat(24.0)), pal.accent);
    } else {
        p.circle_stroke(c, 10.0, Stroke::new(1.5_f32, pal.txt_dim.gamma_multiply(0.6)));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A plain button with an icon.
pub(super) fn button(ui: &mut egui::Ui, pal: &Pal, ic: Icon, label: &str, h: f32) -> egui::Response {
    let font = egui::FontId::proportional(14.0);
    let w = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.txt).size().x + 52.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), if resp.hovered() || resp.is_pointer_button_down_on() { pal.card_hov } else { pal.card });
    p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
    icon::draw(p, ic, Rect::from_center_size(Pos2::new(rect.left() + 20.0, rect.center().y), Vec2::splat(17.0)), pal.txt_dim);
    p.text(Pos2::new(rect.left() + 36.0, rect.center().y), egui::Align2::LEFT_CENTER, label, font, pal.txt);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
