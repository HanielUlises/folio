//! A document in a window of its own, beside the main one, the way a browser
//! opens a tab in a new window: drag a tab off the strip, or pick "Open in
//! new window" from a tab's or a card's menu.
//!
//! A document opened from the file manager while another is being read comes
//! up in a window too. Tabs stay as they were: a window is an extra.
//!
//! A window is only a view of the document: it scrolls, zooms and shows the
//! highlights. Its name in the bar is its tab: dragged onto the main window
//! (or with the button beside it) the document joins the tabs there. It is not a
//! second Folio. It shares the main window's engine, library and settings,
//! and opening one costs a file open plus the pages it shows. The engine
//! keeps the window's document apart from the main window's, so the
//! document being read there is never closed or read again.

use super::*;

/// Most windows open at once.
const MAX_WINDOWS: usize = 6;
/// Space around and between the pages, in screen points.
const MARGIN: f32 = 16.0;
const GAP: f32 = 12.0;
/// The top bar's height.
const BAR_H: f32 = 40.0;
/// Largest page bitmap asked for, in pixels; past that a page is stretched.
const MAX_PIXELS: f32 = 16_000_000.0;
const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 8.0;
/// After a zoom, pages are drawn again once it has rested this long.
const ZOOM_REST: f64 = 0.15;

/// A page of a window's document.
struct Slot {
    size: (f32, f32),
    tex: Option<TextureHandle>,
    /// The scale and tone of the bitmap held, and of the one asked for.
    got: Option<(f32, Tone)>,
    asked: Option<(f32, Tone)>,
}

/// A document shown in a window of its own.
pub(super) struct DocWindow {
    /// The engine's handle for it, also its viewport's.
    key: u64,
    pub(super) id: String,
    path: String,
    name: String,
    pages: Vec<Slot>,
    /// An EPUB (its highlights belong to words, not page spots).
    flow: bool,
    failed: Option<String>,
    /// Screen points per page point.
    zoom: f32,
    fit: bool,
    zoomed_at: f64,
    /// 0-based page to show once the page sizes are known.
    start: Option<u32>,
    offset: Vec2,
    set_offset: Option<Vec2>,
    /// 0-based page in the middle of the window.
    current: u32,
    /// Marks Folio had saved into the file, shown when the library has none
    /// of its own for this document.
    file_marks: Vec<PdfHighlight>,
    closed: bool,
    /// Asked to go back into the main window as a tab.
    back: bool,
}

impl DocWindow {
    fn viewport(&self) -> egui::ViewportId {
        viewport_of(self.key)
    }
}

fn viewport_of(key: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("folio-window", key))
}

/// The window icon, decoded once.
fn icon() -> Option<std::sync::Arc<egui::IconData>> {
    static ICON: std::sync::OnceLock<Option<std::sync::Arc<egui::IconData>>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| crate::window_icon().map(std::sync::Arc::new)).clone()
}

/// A mark read from the file, as the library keeps them.
fn from_file(m: &SaveHighlight) -> PdfHighlight {
    PdfHighlight {
        id: String::new(),
        page: m.page + 1,
        rects: m.rects.iter().map(|r| HighlightRect { x: r[0], y: r[1], w: r[2], h: r[3] }).collect(),
        color: m.color.clone(),
        note: m.note.clone(),
        kind: m.kind,
        size: m.size,
        style: m.style,
        ..Default::default()
    }
}

impl Folio {
    /// Whether documents can go into windows of their own here: not on a
    /// phone, nor in the touch layout.
    pub(super) fn can_pop_out(&self) -> bool {
        cfg!(not(target_os = "android")) && !self.mobile && !platform::is_phone()
    }

    /// Show a document in a window of its own (or bring its window forward).
    pub(super) fn open_window(&mut self, ctx: &egui::Context, id: String, path: String, name: String) {
        if let Some(w) = self.windows.iter().find(|w| w.id == id) {
            ctx.send_viewport_cmd_to(w.viewport(), egui::ViewportCommand::Focus);
            return;
        }
        if self.windows.len() >= MAX_WINDOWS {
            self.toast(ctx, &trf!("Up to {n} windows at once", n = MAX_WINDOWS));
            return;
        }
        if !std::path::Path::new(&path).exists() {
            self.toast(ctx, &trf!("“{name}” is no longer there", name = one_line(&name)));
            return;
        }
        self.window_key += 1;
        let key = self.window_key;
        let start = self.data.positions.get(&id).map_or(0, |p| p.page.saturating_sub(1));
        self.worker.send(Req::ViewOpen { key, path: path.clone() });
        self.windows.push(DocWindow {
            key,
            id,
            path,
            name,
            pages: Vec::new(),
            flow: false,
            failed: None,
            zoom: 1.0,
            fit: true,
            zoomed_at: -10.0,
            start: Some(start),
            offset: Vec2::ZERO,
            set_offset: None,
            current: start,
            file_marks: Vec::new(),
            closed: false,
            back: false,
        });
        ctx.request_repaint();
    }

    /// Take tab `i` out of the main window into a window of its own, at the
    /// page it was on.
    pub(super) fn pop_out_tab(&mut self, ctx: &egui::Context, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        let (id, path, name) = (t.id.clone(), t.path.clone(), t.name.clone());
        let on_screen = self.reader.as_ref().is_some_and(|r| r.pdf_id == id);
        if on_screen && !self.can_switch_tab() {
            self.toast(ctx, tr("Finish saving or signing first"));
            return;
        }
        if self.windows.len() >= MAX_WINDOWS && !self.windows.iter().any(|w| w.id == id) {
            self.toast(ctx, &trf!("Up to {n} windows at once", n = MAX_WINDOWS));
            return;
        }
        // The window opens where the tab was.
        if on_screen {
            self.remember_position();
        }
        self.close_tab(ctx, i);
        self.open_window(ctx, id, path, name);
    }

    /// What the engine sent for a window.
    pub(super) fn window_res(&mut self, ctx: &egui::Context, res: Res) {
        match res {
            Res::ViewOpened { key, sizes, flow } => {
                let Some(w) = self.windows.iter_mut().find(|w| w.key == key) else { return };
                w.pages = sizes.into_iter().map(|size| Slot { size, tex: None, got: None, asked: None }).collect();
                w.flow = flow;
                w.failed = None;
            }
            Res::ViewFailed { key, err } => {
                if let Some(w) = self.windows.iter_mut().find(|w| w.key == key) {
                    w.failed = Some(err);
                }
            }
            Res::ViewPage { key, page, scale, tone, img, marks } => {
                let Some(w) = self.windows.iter_mut().find(|w| w.key == key) else { return };
                w.file_marks.extend(marks.iter().map(from_file));
                let Some(slot) = w.pages.get_mut(page as usize) else { return };
                // Asked for at another scale since: this one is still better
                // than a blank page, but the newer one is on its way.
                slot.tex = Some(ctx.load_texture(format!("win{key}-{page}"), img, egui::TextureOptions::LINEAR));
                slot.got = Some((scale, tone));
            }
            _ => {}
        }
    }

    /// Draw every window, and act on the ones closed or sent back.
    pub(super) fn ui_windows(&mut self, ctx: &egui::Context) {
        if self.windows.is_empty() {
            return;
        }
        // Where the main window is on the screen, for a window's tab
        // dragged onto it.
        self.main_rect.set(ctx.input(|i| i.viewport().inner_rect));
        let mut wins = std::mem::take(&mut self.windows);
        for w in &mut wins {
            self.ui_window(ctx, w);
        }
        let mut back = None;
        for w in wins {
            if !(w.closed || w.back) {
                self.windows.push(w);
                continue;
            }
            self.worker.send(Req::ViewClose { key: w.key });
            // Its page is where the document opens next, unless the main
            // window is showing it (that keeps its own place).
            if !w.pages.is_empty() && self.reader.as_ref().is_none_or(|r| r.pdf_id != w.id) {
                let pos = self.data.positions.entry(w.id.clone()).or_insert(ReadPos { page: 1, zoom: 1.0, pages: 0, opened: 0, anchor: None, rot: 0, book: None });
                pos.page = w.current + 1;
                pos.opened = now_ms();
                self.save();
            }
            if w.back {
                back = Some((w.id, w.path, w.name));
            }
        }
        if let Some((id, path, name)) = back {
            self.open_reader_path(id, path, name);
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        }
    }

    fn ui_window(&self, ctx: &egui::Context, w: &mut DocWindow) {
        let title = format!("{} — Folio", one_line(&w.name));
        let mut b = egui::ViewportBuilder::default().with_title(title).with_inner_size([860.0, 1000.0]).with_min_inner_size([360.0, 420.0]).with_app_id("folio");
        if let Some(icon) = icon() {
            b = b.with_icon(icon);
        }
        let pal = self.pal;
        ctx.show_viewport_immediate(w.viewport(), b, |ctx, class| {
            if ctx.input(|i| i.viewport().close_requested()) {
                w.closed = true;
            }
            if class == egui::ViewportClass::Embedded {
                // No second window here: shown inside the main one.
                let mut open = true;
                egui::Window::new(one_line(&w.name)).id(egui::Id::new(("folio-window", w.key))).open(&mut open).default_size([560.0, 720.0]).show(ctx, |ui| self.window_body(ui, w));
                w.closed |= !open;
            } else {
                egui::CentralPanel::default().frame(egui::Frame::NONE.fill(pal.bg)).show(ctx, |ui| self.window_body(ui, w));
            }
        });
    }

    fn window_body(&self, ui: &mut egui::Ui, w: &mut DocWindow) {
        let pal = self.pal;
        let now = ui.input(|i| i.time);
        // Keys: Ctrl+W closes; Ctrl+= / Ctrl+- / Ctrl+0 zoom.
        let (close, zin, zout, zfit) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::W),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Equals) | i.consume_key(egui::Modifiers::COMMAND, egui::Key::Plus),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Minus),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::Num0),
            )
        });
        w.closed |= close;
        let mut zoom_to: Option<f32> = None;
        let mut fit = zfit;
        if zin {
            zoom_to = Some(w.zoom * 1.2);
        }
        if zout {
            zoom_to = Some(w.zoom / 1.2);
        }

        // The bar: the name on the left; page, zoom and "back to the main
        // window" on the right.
        let full = ui.available_rect_before_wrap();
        let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), BAR_H));
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(Vec2::new(8.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        {
            let ui = &mut bar_ui;
            ui.spacing_mut().item_spacing.x = 2.0;
            let btn = |ui: &mut egui::Ui, ic: Icon, tip: &str| icon::button(ui, ic, 30.0, pal.txt_dim, pal.card_hov).on_hover_text(tip);
            if btn(ui, Icon::Minimize, tr("Add to the tabs")).clicked() {
                w.back = true;
            }
            ui.add_space(6.0);
            if btn(ui, Icon::ZoomIn, tr("Zoom in")).clicked() {
                zoom_to = Some(w.zoom * 1.2);
            }
            let font = egui::FontId::proportional(12.5);
            let pct = format!("{}%", (w.zoom * 100.0).round() as i32);
            let (r, _) = ui.allocate_exact_size(Vec2::new(46.0, 30.0), Sense::hover());
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, pct, font.clone(), pal.txt_dim);
            if btn(ui, Icon::ZoomOut, tr("Zoom out")).clicked() {
                zoom_to = Some(w.zoom / 1.2);
            }
            let fit_resp = btn(ui, Icon::FitWidth, tr("Fit width"));
            if w.fit {
                ui.painter().rect_stroke(fit_resp.rect.shrink(1.0), CornerRadius::same(6), Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.6)), egui::StrokeKind::Inside);
            }
            if fit_resp.clicked() {
                fit = true;
            }
            if !w.pages.is_empty() {
                ui.add_space(6.0);
                let page = format!("{} / {}", w.current + 1, w.pages.len());
                let pw = ui.painter().layout_no_wrap(page.clone(), font.clone(), pal.txt_dim).size().x + 12.0;
                let (r, _) = ui.allocate_exact_size(Vec2::new(pw, 30.0), Sense::hover());
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, page, font.clone(), pal.txt_dim);
            }
            // The name takes what is left. It is the window's tab: dragged
            // onto the main window, the document joins the tabs there.
            let room = ui.available_width() - 8.0;
            if room > 24.0 {
                let nfont = egui::FontId::proportional(13.5);
                let shown = fit_text(ui.painter(), &w.name, &nfont, room - 16.0);
                let text_w = ui.painter().layout_no_wrap(shown.clone(), nfont.clone(), pal.txt).size().x + 16.0;
                let (slot, _) = ui.allocate_exact_size(Vec2::new(room, 30.0), Sense::hover());
                let r = Rect::from_min_size(slot.min, Vec2::new(text_w.min(room), 30.0));
                let resp = ui.interact(r, egui::Id::new(("win-tab", w.key)), Sense::drag());
                if resp.hovered() || resp.dragged() {
                    ui.painter().rect_filled(r, CornerRadius::same(5), pal.card_hov);
                }
                ui.painter().text(Pos2::new(r.left() + 8.0, r.center().y), egui::Align2::LEFT_CENTER, &shown, nfont, pal.txt);
                if resp.dragged() {
                    self.drag_hint(ui.ctx(), &w.name);
                }
                if resp.drag_stopped() && self.over_main(ui.ctx()) {
                    w.back = true;
                }
                let tip = if shown != one_line(&w.name) { format!("{}\n{}", one_line(&w.name), tr("Drag onto the main window to add it to the tabs")) } else { tr("Drag onto the main window to add it to the tabs").to_string() };
                resp.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(tip);
            }
        }
        ui.painter().hline(full.x_range(), bar.bottom() - 0.5, Stroke::new(1.0_f32, pal.border));

        let area = Rect::from_min_max(Pos2::new(full.left(), bar.bottom()), full.max);
        ui.painter().rect_filled(area, CornerRadius::ZERO, pal.page_bg);
        let mut page_ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
        if let Some(err) = &w.failed {
            page_ui.add_space(40.0);
            page_ui.vertical_centered(|ui| {
                ui.set_max_width((area.width() - 48.0).max(120.0));
                ui.add(egui::Label::new(egui::RichText::new(err).color(pal.txt_dim)).wrap());
            });
            return;
        }
        if w.pages.is_empty() {
            return;
        }

        // Zoom: fit to the width, or from the keys, buttons or Ctrl+wheel,
        // keeping the spot under the pointer (else the top middle) in place.
        let widest = w.pages.iter().map(|s| s.size.0).fold(1.0f32, f32::max);
        let fit_zoom = ((area.width() - 2.0 * MARGIN - 12.0) / widest).clamp(MIN_ZOOM, MAX_ZOOM);
        let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| area.contains(*p));
        let wheel = ui.input(|i| i.zoom_delta());
        if pointer.is_some() && (wheel - 1.0).abs() > 1e-4 {
            zoom_to = Some(w.zoom * wheel);
        }
        if fit {
            w.fit = true;
        }
        let new_zoom = match zoom_to {
            Some(z) => {
                w.fit = false;
                z.clamp(MIN_ZOOM, MAX_ZOOM)
            }
            None if w.fit => fit_zoom,
            None => w.zoom,
        };
        if (new_zoom - w.zoom).abs() > 1e-4 {
            let k = new_zoom / w.zoom;
            let anchor = pointer.map_or(Vec2::new(area.width() / 2.0, 0.0), |p| p - area.min);
            let off = w.set_offset.unwrap_or(w.offset);
            w.set_offset = Some(((off + anchor) * k - anchor).max(Vec2::ZERO));
            w.zoom = new_zoom;
            w.zoomed_at = now;
        }
        let zoom = w.zoom;

        // Where each page goes, from the top of the content.
        let mut tops = Vec::with_capacity(w.pages.len());
        let mut y = MARGIN;
        for s in &w.pages {
            tops.push(y);
            y += s.size.1 * zoom + GAP;
        }
        let content = Vec2::new((widest * zoom + 2.0 * MARGIN).max(area.width() - 12.0), y - GAP + MARGIN);
        if let Some(p) = w.start.take() {
            let i = (p as usize).min(w.pages.len() - 1);
            w.set_offset = Some(Vec2::new(w.set_offset.map_or(0.0, |o| o.x), tops[i] - MARGIN));
        }

        // Paging keys.
        let view_h = area.height();
        let step = page_ui.input(|i| {
            let mut d = 0.0;
            if i.key_pressed(egui::Key::PageDown) || (i.key_pressed(egui::Key::Space) && !i.modifiers.shift) {
                d += view_h * 0.9;
            }
            if i.key_pressed(egui::Key::PageUp) || (i.key_pressed(egui::Key::Space) && i.modifiers.shift) {
                d -= view_h * 0.9;
            }
            if i.key_pressed(egui::Key::ArrowDown) {
                d += 60.0;
            }
            if i.key_pressed(egui::Key::ArrowUp) {
                d -= 60.0;
            }
            if i.key_pressed(egui::Key::Home) {
                d = -f32::INFINITY;
            }
            if i.key_pressed(egui::Key::End) {
                d = f32::INFINITY;
            }
            d
        });
        if step != 0.0 {
            let off = w.set_offset.unwrap_or(w.offset);
            let y = (off.y + step).clamp(0.0, (content.y - view_h).max(0.0));
            w.set_offset = Some(Vec2::new(off.x, y));
        }

        let mut scroll = egui::ScrollArea::both().id_salt(("win-scroll", w.key)).auto_shrink([false, false]);
        if let Some(o) = w.set_offset.take() {
            scroll = scroll.scroll_offset(o);
        }
        let tone = if w.flow && self.data.epub_app_paper {
            let c = |c: Color32| [c.r(), c.g(), c.b()];
            Tone::Paper { ink: c(pal.txt), paper: c(pal.page_bg), dark: Pal::is_dark(&self.data.theme) }
        } else {
            self.tone
        };
        let ppp = ui.ctx().pixels_per_point();
        let resting = now - w.zoomed_at >= ZOOM_REST;
        if !resting {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(ZOOM_REST));
        }
        // The library's marks for the document; the file's, if it has none.
        let marks: &[PdfHighlight] = if w.flow {
            &[]
        } else {
            self.data.highlights.get(&w.id).map_or(&w.file_marks, |v| v)
        };
        let out = scroll.show(&mut page_ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(content, Sense::hover());
            let clip = ui.clip_rect();
            let near = clip.expand2(Vec2::new(0.0, clip.height()));
            let keep = clip.expand2(Vec2::new(0.0, clip.height() * 3.0));
            let p = ui.painter().with_clip_rect(clip);
            let paper = Color32::from_rgb(tone.paper()[0], tone.paper()[1], tone.paper()[2]);
            let mid = clip.center().y;
            for (i, slot) in w.pages.iter_mut().enumerate() {
                let size = Vec2::new(slot.size.0, slot.size.1) * zoom;
                let r = Rect::from_min_size(Pos2::new(rect.left() + (content.x - size.x) / 2.0, rect.top() + tops[i]), size);
                if r.top() <= mid && r.bottom() + GAP >= mid {
                    w.current = i as u32;
                }
                if !r.intersects(keep) {
                    if slot.tex.is_some() || slot.asked.is_some() {
                        slot.tex = None;
                        slot.got = None;
                        slot.asked = None;
                    }
                    continue;
                }
                if !r.intersects(near) {
                    continue;
                }
                // Ask for a bitmap at this zoom (once it has rested).
                let px = slot.size.0 * slot.size.1;
                let scale = (zoom * ppp).min((MAX_PIXELS / px.max(1.0)).sqrt());
                let want = Some((scale, tone));
                let stale = slot.got.is_none_or(|(s, t)| (s - scale).abs() > 1e-3 || t != tone);
                if stale && slot.asked != want && (resting || slot.tex.is_none()) {
                    let prefetch = !r.intersects(clip);
                    self.worker.send(Req::ViewRender { key: w.key, page: i as u32, scale, tone, prefetch });
                    slot.asked = want;
                }
                if !r.intersects(clip) {
                    continue;
                }
                p.rect_filled(r.translate(Vec2::new(0.0, 1.5)), CornerRadius::same(2), Color32::from_black_alpha(40));
                p.rect_filled(r, CornerRadius::ZERO, paper);
                if let Some(tex) = &slot.tex {
                    p.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                }
                draw_marks(&p, ui.ctx(), marks, i as u32 + 1, r, slot.size, zoom);
            }
        });
        w.offset = out.state.offset;
    }
}

impl Folio {
    /// Whether the pointer, in the window `ctx` draws, is over the main
    /// window (where letting go of the window's tab adds it to the tabs).
    fn over_main(&self, ctx: &egui::Context) -> bool {
        let Some(main) = self.main_rect.get() else { return false };
        let (inner, at) = ctx.input(|i| (i.viewport().inner_rect, i.pointer.latest_pos()));
        match (inner, at) {
            (Some(inner), Some(at)) => main.contains(inner.min + at.to_vec2()),
            _ => false,
        }
    }

    /// While the window's tab is dragged: what letting go does.
    fn drag_hint(&self, ctx: &egui::Context, name: &str) {
        let pal = self.pal;
        let Some(at) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        let over = self.over_main(ctx);
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("win-tab-hint")));
        let font = egui::FontId::proportional(12.5);
        let hint_font = egui::FontId::proportional(11.5);
        let text = fit_text(&painter, name, &font, 220.0);
        let hint = if over { tr("Release to add it to the tabs") } else { tr("Drag onto the main window to add it to the tabs") };
        let w = painter.layout_no_wrap(text.clone(), font.clone(), pal.txt).size().x.max(painter.layout_no_wrap(hint.to_string(), hint_font.clone(), pal.txt_dim).size().x) + 44.0;
        let card = Rect::from_min_size(at + Vec2::new(14.0, 10.0), Vec2::new(w, 46.0));
        painter.rect_filled(card, CornerRadius::same(6), pal.card);
        painter.rect_stroke(card, CornerRadius::same(6), Stroke::new(1.0_f32, if over { pal.accent } else { pal.border }), egui::StrokeKind::Inside);
        icon::draw(&painter, Icon::Book, Rect::from_center_size(Pos2::new(card.left() + 18.0, card.center().y), Vec2::splat(16.0)), pal.accent);
        painter.text(Pos2::new(card.left() + 34.0, card.top() + 15.0), egui::Align2::LEFT_CENTER, text, font, pal.txt);
        painter.text(Pos2::new(card.left() + 34.0, card.top() + 32.0), egui::Align2::LEFT_CENTER, hint, hint_font, pal.txt_dim);
    }
}

/// The marks on page `page` (1-based), drawn over the page at `r`.
fn draw_marks(p: &egui::Painter, ctx: &egui::Context, marks: &[PdfHighlight], page: u32, r: Rect, (w_pts, h_pts): (f32, f32), zoom: f32) {
    let disp = r.size();
    let turn = rotate::Turn::new(0, r, disp);
    for hl in marks.iter().filter(|h| h.page == page) {
        match hl.kind {
            MarkKind::Highlight => {
                let col = parse_hex(&hl.color).gamma_multiply(0.42);
                for q in &hl.rects {
                    let hr = Rect::from_min_size(Pos2::new(r.left() + q.x * disp.x, r.top() + q.y * disp.y), Vec2::new(q.w * disp.x, q.h * disp.y));
                    p.rect_filled(hr, CornerRadius::same(2), col);
                }
            }
            MarkKind::Note => {
                let b = pin_screen_rect(hl, r, disp, zoom);
                let radius = CornerRadius::same((b.width() * 0.22) as u8);
                p.rect_filled(b, radius, parse_hex(&hl.color));
                p.rect_stroke(b, radius, Stroke::new(1.0_f32, Color32::from_black_alpha(70)), egui::StrokeKind::Inside);
                icon::draw(p, Icon::Note, b.shrink(b.width() * 0.2), Color32::from_black_alpha(200));
            }
            MarkKind::Text => {
                if hl.rects.is_empty() {
                    continue;
                }
                let mut shown = hl.clone();
                textbox::fit(ctx, &mut shown, w_pts, h_pts);
                let q = shown.rects[0];
                let b = Rect::from_min_size(Pos2::new(r.left() + q.x * disp.x, r.top() + q.y * disp.y), Vec2::new(q.w * disp.x, q.h * disp.y));
                textbox::draw(&p.with_clip_rect(r.intersect(p.clip_rect())), ctx, &shown, b, zoom, &turn);
            }
        }
    }
}
