//! Getting started: a few first choices — language, look, reading, comfort —
//! one step at a time, each taking effect as it's picked, and all of it
//! skippable. Shown once on the first start, and again from Settings.

use super::*;

/// The steps: welcome and language, look, reading, comfort, ready.
const STEPS: usize = 5;
/// How long a step takes to slide in.
const STEP_IN: f64 = 0.34;
/// How long the whole screen takes to fade away when done.
const FADE_OUT: f64 = 0.22;

pub(super) struct Intro {
    step: usize,
    /// When the current step came in (set on its first frame), and from
    /// which side: 1 going on, -1 going back.
    at: Option<f64>,
    dir: f32,
    /// Done or skipped: when the screen started fading away.
    closing: Option<f64>,
}

impl Intro {
    pub(super) fn new() -> Self {
        Self { step: 0, at: None, dir: 1.0, closing: None }
    }
}

/// What the step's buttons and keys asked for this frame.
enum Go {
    Back,
    Next,
    Skip,
}

fn ease(k: f32) -> f32 {
    1.0 - (1.0 - k.clamp(0.0, 1.0)).powi(3)
}

impl Folio {
    /// Start the walk-through again (from Settings).
    pub(super) fn open_intro(&mut self) {
        self.intro = Some(Intro::new());
    }

    /// Done or skipped: it isn't shown again, and the language question
    /// counts as answered (left alone, Folio follows the system's).
    fn close_intro(&mut self, now: f64) {
        if let Some(st) = &mut self.intro {
            if st.closing.is_none() {
                st.closing = Some(now);
            }
        }
        self.data.intro_done = true;
        self.data.lang_asked = true;
        self.save();
    }

    pub(super) fn ui_intro(&mut self, ctx: &egui::Context) {
        let Some(st) = &mut self.intro else { return };
        let now = ctx.input(|i| i.time);
        let reduced = super::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed);
        let at = *st.at.get_or_insert(now);
        let (step, dir, closing) = (st.step, st.dir, st.closing);

        // Fading away: once faded, gone.
        let out = match closing {
            Some(t0) if reduced || now - t0 >= FADE_OUT => {
                self.intro = None;
                return;
            }
            Some(t0) => ease(((now - t0) / FADE_OUT) as f32),
            None => 0.0,
        };
        let since = now - at;
        let k = if reduced { 1.0 } else { ease((since / STEP_IN) as f32) };
        // Steps with something moving in them, and any step still sliding
        // in, draw again next frame.
        if !reduced && (k < 1.0 || out > 0.0 || step == 2 || (step == STEPS - 1 && since < 1.2) || (step == 0 && since < 1.0)) {
            ctx.request_repaint();
        }

        let pal = self.pal;
        let mobile = self.mobile;
        let screen = ctx.screen_rect();
        let safe = self.safe_rect(ctx);
        let fade_in = mobile::appear(ctx, "intro", 0.3);
        let mut go: Option<Go> = None;

        egui::Area::new(egui::Id::new("intro"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.set_opacity(fade_in * (1.0 - out));
                // The screen is the intro's alone: nothing behind takes a tap.
                ui.painter().rect_filled(screen, CornerRadius::ZERO, pal.bg);
                let _ = ui.interact(screen, egui::Id::new("intro-bg"), Sense::click());

                let pad = if mobile { 16.0 } else { 40.0 };
                let col_w = (safe.width() - 2.0 * pad).min(560.0);
                let x0 = safe.center().x - col_w / 2.0;
                let top_h = 52.0;
                let bottom_h = if mobile { 82.0 } else { 76.0 };
                let top = Rect::from_min_size(Pos2::new(x0, safe.top() + if mobile { 6.0 } else { 18.0 }), Vec2::new(col_w, top_h));
                let bottom = Rect::from_min_max(Pos2::new(x0, safe.bottom() - bottom_h), Pos2::new(x0 + col_w, safe.bottom()));
                let mid = Rect::from_min_max(Pos2::new(x0, top.bottom()), Pos2::new(x0 + col_w, bottom.top()));

                // Top: how far along, as a filling line, and Skip.
                let p = ui.painter();
                let fill = ui.ctx().animate_value_with_time(egui::Id::new("intro-progress"), (step + 1) as f32 / STEPS as f32, super::motion(0.35));
                let track = Rect::from_min_size(Pos2::new(top.left(), top.top() + 8.0), Vec2::new(col_w, 3.0));
                p.rect_filled(track, CornerRadius::same(2), pal.border);
                p.rect_filled(Rect::from_min_size(track.min, Vec2::new(col_w * fill, 3.0)), CornerRadius::same(2), pal.accent);
                let step_text = trf!("Step {n} of {m}", n = step + 1, m = STEPS);
                p.text(Pos2::new(top.left(), track.bottom() + 22.0), egui::Align2::LEFT_CENTER, step_text, egui::FontId::proportional(13.0), pal.txt_dim);
                if step + 1 < STEPS {
                    let font = egui::FontId::proportional(14.0);
                    let w = p.layout_no_wrap(tr("Skip").to_string(), font.clone(), pal.txt).size().x + 28.0;
                    let r = Rect::from_min_size(Pos2::new(top.right() - w, track.bottom() + 22.0 - 22.0), Vec2::new(w, 44.0));
                    let resp = ui.interact(r, egui::Id::new("intro-skip"), Sense::click());
                    if resp.hovered() || resp.is_pointer_button_down_on() {
                        ui.painter().rect_filled(r.shrink2(Vec2::new(0.0, 6.0)), CornerRadius::same(8), pal.card_hov);
                    }
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, tr("Skip"), font, pal.txt_dim);
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Keep the defaults; change them any time in Settings")).clicked() {
                        go = Some(Go::Skip);
                    }
                }

                // Middle: the step, sliding in from the side it comes from.
                let dx = (1.0 - k) * 36.0 * dir;
                ui.scope_builder(egui::UiBuilder::new().max_rect(mid.translate(Vec2::new(dx, 0.0))), |ui| {
                    ui.set_clip_rect(mid.expand2(Vec2::new(pad, 0.0)).intersect(screen));
                    ui.multiply_opacity(k);
                    egui::ScrollArea::vertical().auto_shrink([false, false]).id_salt(("intro-step", step)).show(ui, |ui| {
                        ui.set_width(col_w);
                        match step {
                            0 => self.intro_welcome(ui, since),
                            1 => self.intro_look(ui),
                            2 => self.intro_reading(ui, now, reduced),
                            3 => self.intro_comfort(ui),
                            _ => self.intro_ready(ui, since, reduced),
                        }
                        ui.add_space(12.0);
                    });
                });

                // Bottom: Back and Next (or Start, at the end).
                let bw = if mobile { ((col_w - 12.0) / 2.0).max(120.0) } else { 160.0 };
                let bh = if mobile { 52.0 } else { 44.0 };
                let y = bottom.center().y - bh / 2.0;
                let last = step + 1 == STEPS;
                let next_label = match step {
                    0 => tr("Get started"),
                    _ if last => tr("Start using Folio"),
                    _ => tr("Next"),
                };
                // Alone (first and last steps), the main button takes the row on a phone.
                let alone = step == 0 || last;
                let next_w = if mobile && alone { col_w } else { bw };
                let next_r = Rect::from_min_size(Pos2::new(bottom.right() - next_w, y), Vec2::new(next_w, bh));
                let mut next_ui = ui.new_child(egui::UiBuilder::new().max_rect(next_r));
                if mobile::wide_button(&mut next_ui, &pal, None, next_label, pal.accent, pal.on_accent, next_r.size(), true).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    go = Some(Go::Next);
                }
                if step > 0 && !(mobile && last) {
                    let back_r = Rect::from_min_size(Pos2::new(if mobile { bottom.left() } else { next_r.left() - 12.0 - bw }, y), Vec2::new(bw, bh));
                    let mut back_ui = ui.new_child(egui::UiBuilder::new().max_rect(back_r));
                    if mobile::wide_button(&mut back_ui, &pal, Some(Icon::Back), tr("Back"), pal.card, pal.txt, back_r.size(), false).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        go = Some(Go::Back);
                    }
                }
            });

        // Keys: Enter or → goes on, ← back; Escape skips (on a phone, Back
        // steps back first).
        if closing.is_none() {
            ctx.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) || i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    go = Some(Go::Next);
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) && step > 0 {
                    go = Some(Go::Back);
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                    go = Some(if mobile && step > 0 { Go::Back } else { Go::Skip });
                }
            });
        }
        let Some(go) = go.filter(|_| closing.is_none()) else { return };
        match go {
            Go::Skip => self.close_intro(now),
            Go::Next if step + 1 >= STEPS => self.close_intro(now),
            Go::Next | Go::Back => {
                if let Some(st) = &mut self.intro {
                    let forward = matches!(go, Go::Next);
                    st.step = if forward { step + 1 } else { step.saturating_sub(1) };
                    st.dir = if forward { 1.0 } else { -1.0 };
                    st.at = Some(now);
                }
            }
        }
    }

    /// Step 1: the wordmark, a welcome, and the language.
    fn intro_welcome(&mut self, ui: &mut egui::Ui, since: f64) {
        let pal = self.pal;
        let mobile = self.mobile;
        let mut pick: Option<&str> = None;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.06).clamp(8.0, 40.0));
            if let Some(tex) = &self.logo {
                // The wordmark rises into place and the line under it draws out.
                let reduced = super::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed);
                let k = if reduced { 1.0 } else { ease((since / 0.6) as f32) };
                let h = 76.0;
                let size = Vec2::new(h * tex.aspect_ratio(), h);
                let (r, _) = ui.allocate_exact_size(Vec2::new(size.x, h + 14.0), Sense::hover());
                let img = Rect::from_min_size(Pos2::new(r.center().x - size.x / 2.0, r.top() + (1.0 - k) * 10.0), size);
                egui::Image::new((tex.id(), size)).tint(pal.accent.gamma_multiply(k)).paint_at(ui, img);
                let line_k = if reduced { 1.0 } else { ease(((since - 0.25) / 0.6) as f32) };
                let lw = size.x * 0.5 * line_k;
                ui.painter().line_segment([Pos2::new(r.center().x - lw / 2.0, r.bottom() - 2.0), Pos2::new(r.center().x + lw / 2.0, r.bottom() - 2.0)], Stroke::new(1.5_f32, pal.accent.gamma_multiply(0.7)));
            }
            ui.add_space(16.0);
            ui.label(egui::RichText::new(tr("Welcome to Folio")).color(pal.txt).size(if mobile { 22.0 } else { 24.0 }).strong());
            ui.add_space(6.0);
            wrapped(ui, &pal, tr("A few choices to make it yours. It takes a minute, and any of it can be changed later in Settings."), 15.0, pal.txt_dim);
            ui.add_space(26.0);
            ui.label(egui::RichText::new("Language · Idioma").color(pal.txt_dim).size(13.0));
            ui.add_space(8.0);
            let current = if self.data.lang.is_empty() { i18n::system() } else { i18n::lang() };
            let w = ui.available_width().min(320.0);
            for (code, label, lang) in [("en", "English", i18n::Lang::En), ("es", "Español", i18n::Lang::Es), ("pt", "Português", i18n::Lang::Pt)] {
                let on = current == lang;
                let (fill, ink) = if on { (pal.card_hov, pal.txt) } else { (pal.card, pal.txt_dim) };
                let resp = mobile::wide_button(ui, &pal, Some(if on { Icon::Success } else { Icon::Language }), label, fill, ink, Vec2::new(w, if mobile { 52.0 } else { 46.0 }), on);
                if on {
                    ui.painter().rect_stroke(resp.rect, CornerRadius::same((resp.rect.height() / 2.0) as u8), Stroke::new(1.5_f32, pal.accent), egui::StrokeKind::Inside);
                }
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                    pick = Some(code);
                }
                ui.add_space(10.0);
            }
        });
        if let Some(code) = pick {
            self.set_lang(code);
        }
    }

    /// Step 2: theme and accent, each seen as it would look.
    fn intro_look(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        heading(ui, &pal, tr("How should Folio look?"));
        let ctx = ui.ctx().clone();
        let themes = Pal::themes();
        let accent = self.data.accent.clone();
        let mut picked = None;
        tile_grid(ui, themes.len(), 3, 0.62, |ui, i, size| {
            let (name, label) = themes[i];
            let resp = tile(ui, &pal, size, self.data.theme == name, label, |p, r| paint_theme(p, r, &Pal::themed(name, &accent)));
            if resp.clicked() {
                picked = Some(name);
            }
        });
        ui.add_space(14.0);
        if let Some(key) = accent::choice(ui, &pal, Pal::is_dark(&self.data.theme), &self.data.accent) {
            self.set_accent(&ctx, key);
        }
        if let Some(name) = picked {
            self.set_theme(&ctx, name);
        }
    }

    /// Step 3: the page colour and the layout pages open in.
    fn intro_reading(&mut self, ui: &mut egui::Ui, now: f64, reduced: bool) {
        let pal = self.pal;
        heading(ui, &pal, tr("How do you like to read?"));
        sub_label(ui, &pal, tr("Page colour"));
        let tones = [(Tone::Normal, tr("Normal")), (Tone::Sepia, tr("Sepia")), (Tone::Night, tr("Night"))];
        let mut tone = None;
        tile_row(ui, 3, 0.62, |ui, i, size| {
            let (t, label) = tones[i];
            if tile(ui, &pal, size, self.tone == t, label, |p, r| paint_tone(p, r, &pal, t)).clicked() {
                tone = Some(t);
            }
        });
        ui.add_space(14.0);
        sub_label(ui, &pal, tr("Pages"));
        // The little pages move as each layout does: scrolling up, or
        // turning sideways now and then.
        let t = if reduced { 0.0 } else { now as f32 };
        let paper = self.tone.paper();
        let paper = Color32::from_rgb(paper[0], paper[1], paper[2]);
        let ink = tone_ink(self.tone);
        let mut book = None;
        tile_row(ui, 2, 0.5, |ui, i, size| {
            let (on, label) = if i == 0 { (!self.data.book, tr("Scroll down")) } else { (self.data.book, tr("Turn like a book")) };
            let resp = tile(ui, &pal, size, on, label, |p, r| if i == 0 { paint_scroll(p, r, &pal, paper, ink, t) } else { paint_book(p, r, &pal, paper, ink, t) });
            if resp.clicked() {
                book = Some(i == 1);
            }
        });
        if let Some(t) = tone {
            self.set_tone(t);
        }
        if let Some(b) = book {
            if self.data.book != b {
                self.data.book = b;
                self.save();
            }
        }
    }

    /// Step 4: interface size, performance mode, updates.
    fn intro_comfort(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        heading(ui, &pal, tr("Make it comfortable"));
        let cur = if self.data.ui_scale > 0.0 { self.data.ui_scale } else { 1.0 };
        let labels: Vec<&str> = settings::SCALES.iter().map(|(_, l)| *l).collect();
        if let Some(i) = settings::choice(ui, &pal, tr("Interface size"), None, &labels, settings::SCALES.iter().position(|(s, _)| (s - cur).abs() < 0.01)) {
            self.data.ui_scale = settings::SCALES[i].0;
            self.apply_scale(&ctx);
            self.save();
        }
        ui.add_space(6.0);
        if settings::toggle(ui, &pal, tr("Performance mode"), Some(tr("No animations, for slower devices")), self.data.perf_mode) {
            self.data.perf_mode = !self.data.perf_mode;
            self.save();
        }
        if settings::toggle(ui, &pal, tr("Check for updates"), Some(tr("When Folio starts")), !self.data.no_update_check) {
            self.data.no_update_check = !self.data.no_update_check;
            self.save();
        }
        let can_auto = cfg!(any(target_os = "linux", target_os = "windows")) && !self.data.no_update_check;
        if can_auto && settings::toggle(ui, &pal, tr("Install updates automatically"), Some(tr("Download and install new versions without asking")), self.data.auto_update) {
            self.data.auto_update = !self.data.auto_update;
            self.save();
        }
    }

    /// Step 5: done, with a tick that draws itself.
    fn intro_ready(&mut self, ui: &mut egui::Ui, since: f64, reduced: bool) {
        let pal = self.pal;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.1).clamp(12.0, 60.0));
            let (r, _) = ui.allocate_exact_size(Vec2::splat(96.0), Sense::hover());
            let ring = if reduced { 1.0 } else { ease(((since - 0.05) / 0.5) as f32) };
            let tick = if reduced { 1.0 } else { ease(((since - 0.4) / 0.35) as f32) };
            let c = r.center();
            let stroke = Stroke::new(3.0_f32, pal.accent);
            // The ring, drawn round from the top.
            let n = (64.0 * ring).ceil() as usize;
            if n >= 1 {
                let pts: Vec<Pos2> = (0..=n)
                    .map(|j| {
                        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * ring * j as f32 / n as f32;
                        c + 40.0 * Vec2::new(a.cos(), a.sin())
                    })
                    .collect();
                ui.painter().add(egui::Shape::line(pts, stroke));
            }
            // The tick, drawn along its two strokes.
            let path = [c + Vec2::new(-17.0, 1.0), c + Vec2::new(-5.0, 13.0), c + Vec2::new(18.0, -12.0)];
            let lens = [(path[1] - path[0]).length(), (path[2] - path[1]).length()];
            let mut left = tick * (lens[0] + lens[1]);
            let mut pts = vec![path[0]];
            for s in 0..2 {
                let d = left.min(lens[s]);
                if d <= 0.0 {
                    break;
                }
                pts.push(path[s] + (path[s + 1] - path[s]) * (d / lens[s]));
                left -= d;
            }
            if pts.len() > 1 {
                ui.painter().add(egui::Shape::line(pts, Stroke::new(4.0_f32, pal.accent)));
            }
            ui.add_space(22.0);
            ui.label(egui::RichText::new(tr("You're all set")).color(pal.txt).size(22.0).strong());
            ui.add_space(6.0);
            let line = if self.data.pdfs.is_empty() {
                tr("Open a document, or drop some in to start a library. Settings has all of this, and more.")
            } else {
                tr("Your library is just as it was. Settings has all of this, and more.")
            };
            wrapped(ui, &pal, line, 15.0, pal.txt_dim);
        });
    }
}

/// A step's title.
fn heading(ui: &mut egui::Ui, pal: &Pal, title: &str) {
    ui.add_space(10.0);
    ui.add(egui::Label::new(egui::RichText::new(title).color(pal.txt).size(21.0).strong()).wrap());
    ui.add_space(18.0);
}

fn sub_label(ui: &mut egui::Ui, pal: &Pal, text: &str) {
    ui.label(egui::RichText::new(text).color(pal.txt).size(15.0));
    ui.add_space(6.0);
}

/// Centred text that wraps within the column.
fn wrapped(ui: &mut egui::Ui, pal: &Pal, text: &str, size: f32, color: Color32) {
    let _ = pal;
    let w = ui.available_width().min(440.0);
    ui.scope(|ui| {
        ui.set_max_width(w);
        ui.add(egui::Label::new(egui::RichText::new(text).color(color).size(size)).wrap().halign(egui::Align::Center));
    });
}

/// `n` tiles side by side across the column, each `ratio` as tall (for its
/// picture) as it is wide, plus room for its label.
pub(super) fn tile_row(ui: &mut egui::Ui, n: usize, ratio: f32, each: impl FnMut(&mut egui::Ui, usize, Vec2)) {
    tile_grid(ui, n, n, ratio, each);
}

/// `n` tiles, `cols` to a row, all the same size; a short last row keeps
/// that size and sits centred under the full ones.
pub(super) fn tile_grid(ui: &mut egui::Ui, n: usize, cols: usize, ratio: f32, mut each: impl FnMut(&mut egui::Ui, usize, Vec2)) {
    let gap = 10.0;
    let cols = cols.clamp(1, n.max(1));
    let w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
    let size = Vec2::new(w, (w * ratio).clamp(56.0, 150.0) + 40.0);
    for row in (0..n).step_by(cols) {
        if row > 0 {
            ui.add_space(gap - ui.spacing().item_spacing.y);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let here = (row + cols).min(n) - row;
            if here < cols {
                ui.add_space((cols - here) as f32 * (w + gap) / 2.0);
            }
            for i in row..(row + cols).min(n) {
                each(ui, i, size);
            }
        });
    }
}

/// A choice shown as a picture with its name under it; the chosen one has
/// an accent outline that fades in.
pub(super) fn tile(ui: &mut egui::Ui, pal: &Pal, size: Vec2, on: bool, label: &str, paint: impl FnOnce(&egui::Painter, Rect)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let sel = ui.ctx().animate_bool_with_time(resp.id.with("on"), on, super::motion(0.18));
    let press = ui.ctx().animate_bool_with_time(resp.id.with("press"), resp.is_pointer_button_down_on(), super::motion(0.08));
    let rect = rect.shrink(press * 1.5);
    let p = ui.painter();
    let hover = resp.hovered() && !on;
    p.rect_filled(rect, CornerRadius::same(10), if hover { pal.card_hov } else { pal.card });
    let pic = Rect::from_min_max(rect.min + Vec2::new(8.0, 8.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 34.0));
    paint(&p.with_clip_rect(pic.intersect(p.clip_rect())), pic);
    let font = egui::FontId::proportional(14.0);
    let text = fit_text(p, label, &font, rect.width() - 16.0);
    p.text(Pos2::new(rect.center().x, rect.bottom() - 17.0), egui::Align2::CENTER_CENTER, &text, font, tabs::lerp_color(pal.txt_dim, pal.txt, sel));
    p.rect_stroke(rect, CornerRadius::same(10), Stroke::new(1.0 + sel, tabs::lerp_color(pal.border, pal.accent, sel)), egui::StrokeKind::Inside);
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if text != label {
        resp.on_hover_text(label)
    } else {
        resp
    }
}

/// A tiny window in a theme: bars, a sidebar and a few cards.
pub(super) fn paint_theme(p: &egui::Painter, r: Rect, t: &Pal) {
    p.rect_filled(r, CornerRadius::same(5), t.bg);
    let bar = Rect::from_min_size(r.min, Vec2::new(r.width(), r.height() * 0.14));
    p.rect_filled(bar, CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 }, t.panel);
    p.rect_filled(Rect::from_center_size(Pos2::new(bar.left() + 12.0, bar.center().y), Vec2::new(12.0, 2.5)), CornerRadius::same(1), t.accent);
    let side = Rect::from_min_max(Pos2::new(r.left(), bar.bottom()), Pos2::new(r.left() + r.width() * 0.26, r.bottom()));
    p.rect_filled(side, CornerRadius { nw: 0, ne: 0, sw: 5, se: 0 }, t.panel);
    for j in 0..3 {
        let y = side.top() + 7.0 + j as f32 * 7.0;
        let line = Rect::from_min_size(Pos2::new(side.left() + 5.0, y), Vec2::new(side.width() * if j == 0 { 0.6 } else { 0.45 }, 2.5));
        p.rect_filled(line, CornerRadius::same(1), if j == 0 { t.accent } else { t.txt_dim.gamma_multiply(0.7) });
    }
    // Two rows of cards.
    let area = Rect::from_min_max(Pos2::new(side.right() + 6.0, bar.bottom() + 6.0), r.max - Vec2::splat(6.0));
    let (cols, rows) = (3, 2);
    let gap = 4.0;
    let cw = (area.width() - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = (area.height() - gap * (rows as f32 - 1.0)) / rows as f32;
    for row in 0..rows {
        for col in 0..cols {
            let c = Rect::from_min_size(Pos2::new(area.left() + col as f32 * (cw + gap), area.top() + row as f32 * (ch + gap)), Vec2::new(cw, ch));
            p.rect_filled(c, CornerRadius::same(2), t.card);
            let cover = Rect::from_min_size(c.min + Vec2::splat(2.0), Vec2::new(c.width() - 4.0, (c.height() * 0.6).max(2.0)));
            p.rect_filled(cover, CornerRadius::same(1), t.page_bg);
            if row == 0 && col == 0 {
                p.rect_filled(Rect::from_min_size(Pos2::new(c.left() + 2.0, c.bottom() - 4.0), Vec2::new(c.width() * 0.5, 1.5)), CornerRadius::ZERO, t.accent);
            }
        }
    }
}

/// The ink a page shows in a tone.
pub(super) fn tone_ink(t: Tone) -> Color32 {
    match t {
        Tone::Sepia => Color32::from_rgb(0x5b, 0x46, 0x2e),
        Tone::Night => Color32::from_rgb(0xd8, 0xd4, 0xcc),
        _ => Color32::from_rgb(0x2a, 0x2a, 0x2a),
    }
}

/// A small page: paper, a heading and lines of text that vary with `seed`.
fn mini_page(p: &egui::Painter, r: Rect, paper: Color32, ink: Color32, seed: u32) {
    p.rect_filled(r.translate(Vec2::new(0.0, 1.0)), CornerRadius::same(2), Color32::from_black_alpha(40));
    p.rect_filled(r, CornerRadius::same(2), paper);
    let m = (r.width() * 0.12).max(3.0);
    let lh = (r.height() / 11.0).max(3.0);
    let mut y = r.top() + m;
    p.rect_filled(Rect::from_min_size(Pos2::new(r.left() + m, y), Vec2::new((r.width() - 2.0 * m) * 0.55, lh * 0.55)), CornerRadius::same(1), ink.gamma_multiply(0.85));
    y += lh * 1.4;
    let mut j = seed;
    while y + lh * 0.4 < r.bottom() - m {
        j = j.wrapping_mul(1103515245).wrapping_add(12345);
        let frac = 0.7 + ((j >> 16) % 30) as f32 / 100.0;
        p.rect_filled(Rect::from_min_size(Pos2::new(r.left() + m, y), Vec2::new((r.width() - 2.0 * m) * frac, lh * 0.32)), CornerRadius::ZERO, ink.gamma_multiply(0.45));
        y += lh * 0.8;
    }
}

/// A page in a tone, on the app's background.
pub(super) fn paint_tone(p: &egui::Painter, r: Rect, pal: &Pal, t: Tone) {
    p.rect_filled(r, CornerRadius::same(5), pal.bg);
    let paper = t.paper();
    let h = r.height() - 10.0;
    let page = Rect::from_center_size(r.center(), Vec2::new((h * 0.75).min(r.width() - 10.0), h));
    mini_page(p, page, Color32::from_rgb(paper[0], paper[1], paper[2]), tone_ink(t), 7);
}

/// Pages in a column, drifting up as when scrolling down.
pub(super) fn paint_scroll(p: &egui::Painter, r: Rect, pal: &Pal, paper: Color32, ink: Color32, t: f32) {
    p.rect_filled(r, CornerRadius::same(5), pal.bg);
    let w = (r.width() * 0.34).min((r.height() - 8.0) * 0.6);
    let h = w * 1.3;
    let pitch = h + 6.0;
    let off = (t * 16.0) % pitch;
    let first = (t * 16.0 / pitch).floor() as u32;
    for j in 0..4 {
        let y = r.top() + 6.0 - off + j as f32 * pitch;
        mini_page(p, Rect::from_min_size(Pos2::new(r.center().x - w / 2.0, y), Vec2::new(w, h)), paper, ink, first + j);
    }
}

/// Two pages side by side; every few seconds the next pair slides in.
pub(super) fn paint_book(p: &egui::Painter, r: Rect, pal: &Pal, paper: Color32, ink: Color32, t: f32) {
    p.rect_filled(r, CornerRadius::same(5), pal.bg);
    let period = 2.8;
    let n = (t / period).floor();
    let phase = t / period - n;
    let slide = ease(((phase - 0.72) / 0.28).max(0.0));
    let h = r.height() - 12.0;
    let w = (h * 0.72).min((r.width() - 30.0) / 2.0);
    let spread = 2.0 * w + 3.0;
    let pitch = r.width() * 0.5 + spread * 0.5 + 10.0;
    for k in 0..2 {
        let x = r.center().x - spread / 2.0 - slide * pitch + k as f32 * pitch;
        let seed = (n as u32 + k) * 2;
        for s in 0..2 {
            let page = Rect::from_min_size(Pos2::new(x + s as f32 * (w + 3.0), r.center().y - h / 2.0), Vec2::new(w, h));
            mini_page(p, page, paper, ink, seed + s);
        }
    }
}
