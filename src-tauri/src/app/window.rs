//! A document in a window of its own, beside the main one, the way a browser
//! opens a tab in a new window: drag a tab off the strip, or pick "Open in
//! new window" from a tab's or a card's menu. A document opened from the
//! file manager while another is being read comes up in a window too. Tabs
//! stay as they were: a window is an extra.
//!
//! A window is the whole reader (its toolbar, sidebar, find bar, tools,
//! highlights, saving and signing), drawn by the very code that draws the
//! main window's. What the reader on screen keeps in `Folio` (the document,
//! the side panel, full screen, its dialogs and notices) is held per window
//! in a `Desk`, swapped in while that window is drawn or hears from the
//! engine. Everything else (the library, settings, the engine itself) is
//! shared, so a window costs its document and the pages it shows, nothing
//! more. On the engine, each window has a seat of its own (see
//! `engine::Seat`): its document stays open there beside the main window's,
//! and a tab taken into a window is handed over as it is, not read again.
//!
//! The window's name in its bar is its tab: dragged onto the main window
//! (or with the button beside it) the document goes back among the tabs,
//! again without being read anew.

use super::*;

/// Most windows open at once.
const MAX_WINDOWS: usize = 6;
/// The bar over the reader, with the document's name.
const BAR_H: f32 = 40.0;

/// What the reader on screen keeps in `Folio`, for one window.
pub(super) struct Desk {
    reader: Option<Reader>,
    /// Its one tab (the reader's code works through tabs).
    tabs: Vec<tabs::Tab>,
    view: View,
    show_outline: bool,
    outline_wide: bool,
    side_tab: SideTab,
    full: bool,
    full_since: f64,
    peek: bool,
    m_immersive: bool,
    mobile: bool,
    toast: Option<Toast>,
    confirm: Option<Confirm>,
    note_edit: Option<NoteEdit>,
    sign_pad: Option<sign::SignPad>,
    signed_done: Option<String>,
    confirm_delete_topic: Option<String>,
    show_new_topic: bool,
    show_new_tag: bool,
    renaming: Option<String>,
    renaming_topic: Option<String>,
    settings_open: bool,
    card_menu: Option<cardmenu::CardMenu>,
    flow_sent: Option<crate::epub::Geom>,
    flow_view: Option<Vec2>,
    flow_wait: Option<(crate::epub::Geom, f64)>,
    last_title: String,
    wheel_raw: (Vec2, Vec2),
    #[cfg(target_os = "linux")]
    pinch_factor: f32,
    modal_was: bool,
    settle_until: f64,
}

/// A document's window.
pub(super) struct DocWindow {
    /// Its seat on the engine, and its viewport.
    key: u64,
    /// The document shown (to bring the window forward when it is opened
    /// again).
    pub(super) id: String,
    desk: Desk,
    closed: bool,
    /// Asked to go back among the main window's tabs.
    back: bool,
}

fn viewport_of(key: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("folio-window", key))
}

/// The window icon, decoded once.
fn icon() -> Option<std::sync::Arc<egui::IconData>> {
    static ICON: std::sync::OnceLock<Option<std::sync::Arc<egui::IconData>>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| crate::window_icon().map(std::sync::Arc::new)).clone()
}

/// How a window's reader starts.
enum Start {
    /// The reader from the main window, with its document handed over on
    /// the engine.
    Live(Box<Reader>),
    /// A tab's reader set aside (its document is opened again).
    Parked(Box<Reader>),
    /// A fresh reader, at the page the document was left on.
    Fresh,
}

impl Folio {
    /// Whether documents can go into windows of their own here: not on a
    /// phone, nor in the touch layout.
    pub(super) fn can_pop_out(&self) -> bool {
        cfg!(not(target_os = "android")) && !self.mobile && !platform::is_phone()
    }

    /// A new window's desk: the side panel as the main window has it, the
    /// rest as a reader starts.
    fn new_desk(&self) -> Desk {
        Desk {
            reader: None,
            tabs: Vec::new(),
            view: View::Reader,
            show_outline: self.show_outline,
            outline_wide: self.outline_wide,
            side_tab: self.side_tab,
            full: false,
            full_since: 0.0,
            peek: false,
            m_immersive: false,
            mobile: false,
            toast: None,
            confirm: None,
            note_edit: None,
            sign_pad: None,
            signed_done: None,
            confirm_delete_topic: None,
            show_new_topic: false,
            show_new_tag: false,
            renaming: None,
            renaming_topic: None,
            settings_open: false,
            card_menu: None,
            flow_sent: None,
            flow_view: None,
            flow_wait: None,
            last_title: String::new(),
            wheel_raw: (Vec2::ZERO, Vec2::ZERO),
            #[cfg(target_os = "linux")]
            pinch_factor: 1.0,
            modal_was: false,
            settle_until: 0.0,
        }
    }

    /// Trade what the reader on screen keeps for `d`'s.
    fn swap_desk(&mut self, d: &mut Desk) {
        use std::mem::swap;
        swap(&mut self.reader, &mut d.reader);
        swap(&mut self.tabs, &mut d.tabs);
        swap(&mut self.view, &mut d.view);
        swap(&mut self.show_outline, &mut d.show_outline);
        swap(&mut self.outline_wide, &mut d.outline_wide);
        swap(&mut self.side_tab, &mut d.side_tab);
        swap(&mut self.full, &mut d.full);
        swap(&mut self.full_since, &mut d.full_since);
        swap(&mut self.peek, &mut d.peek);
        swap(&mut self.m_immersive, &mut d.m_immersive);
        swap(&mut self.mobile, &mut d.mobile);
        swap(&mut self.toast, &mut d.toast);
        swap(&mut self.confirm, &mut d.confirm);
        swap(&mut self.note_edit, &mut d.note_edit);
        swap(&mut self.sign_pad, &mut d.sign_pad);
        swap(&mut self.signed_done, &mut d.signed_done);
        swap(&mut self.confirm_delete_topic, &mut d.confirm_delete_topic);
        swap(&mut self.show_new_topic, &mut d.show_new_topic);
        swap(&mut self.show_new_tag, &mut d.show_new_tag);
        swap(&mut self.renaming, &mut d.renaming);
        swap(&mut self.renaming_topic, &mut d.renaming_topic);
        swap(&mut self.settings_open, &mut d.settings_open);
        swap(&mut self.card_menu, &mut d.card_menu);
        swap(&mut self.flow_sent, &mut d.flow_sent);
        swap(&mut self.flow_view, &mut d.flow_view);
        swap(&mut self.flow_wait, &mut d.flow_wait);
        swap(&mut self.last_title, &mut d.last_title);
        swap(&mut self.wheel_raw, &mut d.wheel_raw);
        #[cfg(target_os = "linux")]
        swap(&mut self.pinch_factor, &mut d.pinch_factor);
        swap(&mut self.modal_was, &mut d.modal_was);
        swap(&mut self.settle_until, &mut d.settle_until);
    }

    /// Run `f` as window `w`: its reader on screen, its seat on the engine,
    /// its ids.
    fn as_window<T>(&mut self, w: &mut DocWindow, f: impl FnOnce(&mut Self) -> T) -> T {
        self.swap_desk(&mut w.desk);
        self.worker.set_seat(w.key);
        DRAWING.store(w.key, std::sync::atomic::Ordering::Relaxed);
        let out = f(self);
        DRAWING.store(0, std::sync::atomic::Ordering::Relaxed);
        self.worker.set_seat(0);
        self.swap_desk(&mut w.desk);
        out
    }

    /// Whether the document `id` is in a window of its own; if so, that
    /// window is brought forward.
    pub(super) fn focus_window_of(&mut self, id: &str) -> bool {
        let Some(w) = self.windows.iter().find(|w| w.id == id) else { return false };
        self.focus_window = Some(w.key);
        true
    }

    /// Show a document in a window of its own (or bring its window forward).
    pub(super) fn open_window(&mut self, ctx: &egui::Context, id: String, path: String, name: String) {
        if self.focus_window_of(&id) {
            return;
        }
        // In a tab here: take it out of its tab, as it is.
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            self.pop_out_tab(ctx, i);
            return;
        }
        if !self.room_for_window(ctx) {
            return;
        }
        if !std::path::Path::new(&path).exists() {
            self.toast(ctx, &trf!("“{name}” is no longer there", name = one_line(&name)));
            return;
        }
        self.window_key += 1;
        let key = self.window_key;
        self.start_window(key, id, path, name, Start::Fresh);
        ctx.request_repaint();
    }

    fn room_for_window(&mut self, ctx: &egui::Context) -> bool {
        if self.windows.len() >= MAX_WINDOWS {
            self.toast(ctx, &trf!("Up to {n} windows at once", n = MAX_WINDOWS));
            return false;
        }
        true
    }

    fn start_window(&mut self, key: u64, id: String, path: String, name: String, start: Start) {
        let mut w = DocWindow { key, id: id.clone(), desk: self.new_desk(), closed: false, back: false };
        self.as_window(&mut w, |f| match start {
            Start::Live(r) => {
                f.tabs = vec![tabs::Tab { id, path, name, parked: None }];
                f.reader = Some(*r);
                f.view = View::Reader;
            }
            Start::Parked(r) => {
                f.worker.send(Req::Open(r.path.clone()));
                f.tabs = vec![tabs::Tab { id, path, name, parked: None }];
                f.reader = Some(*r);
                f.view = View::Reader;
            }
            Start::Fresh => f.open_reader_path(id, path, name),
        });
        self.windows.push(w);
    }

    /// Take tab `i` out of the main window into a window of its own, just
    /// as it is: the document on screen keeps its pages, its place and its
    /// history, and is not read again.
    pub(super) fn pop_out_tab(&mut self, ctx: &egui::Context, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        let (id, path, name) = (t.id.clone(), t.path.clone(), t.name.clone());
        let on_screen = self.reader.as_ref().is_some_and(|r| r.pdf_id == id);
        if on_screen && !self.can_switch_tab() {
            self.toast(ctx, tr("Finish saving or signing first"));
            return;
        }
        if !self.room_for_window(ctx) {
            return;
        }
        self.window_key += 1;
        let key = self.window_key;
        let start = if on_screen {
            self.remember_position();
            let r = self.reader.take().expect("on screen");
            // The engine's open document goes along with it.
            self.worker.send(Req::Hand(key));
            Start::Live(Box::new(r))
        } else {
            match self.tabs[i].parked.take() {
                Some(r) => Start::Parked(r),
                None => Start::Fresh,
            }
        };
        self.tabs.remove(i);
        self.remember_tabs();
        // The main window shows the tab beside it, or the library.
        if on_screen && matches!(self.view, View::Reader) {
            if self.tabs.is_empty() {
                self.view = View::Library;
            } else {
                self.show_tab(ctx, i.min(self.tabs.len() - 1));
            }
        }
        self.start_window(key, id, path, name, start);
        ctx.request_repaint();
    }

    /// What the engine sent for window `seat`, heard as that window.
    pub(super) fn window_res(&mut self, ctx: &egui::Context, seat: u64, res: Res) {
        let Some(i) = self.windows.iter().position(|w| w.key == seat) else { return };
        let mut w = self.windows.remove(i);
        self.as_window(&mut w, |f| f.handle_res(ctx, res));
        self.windows.insert(i, w);
    }

    /// Where each window's document was, for next time (Folio is closing).
    pub(super) fn remember_windows(&mut self) {
        let mut wins = std::mem::take(&mut self.windows);
        for w in &mut wins {
            self.as_window(w, |f| f.remember_position());
        }
        self.windows = wins;
    }

    /// Draw every window, and act on the ones closed or sent back.
    pub(super) fn ui_windows(&mut self, ctx: &egui::Context) {
        if let Some(key) = self.focus_window.take() {
            ctx.send_viewport_cmd_to(viewport_of(key), egui::ViewportCommand::Focus);
        }
        if self.windows.is_empty() {
            return;
        }
        // Where the main window is on the screen, for a window's tab
        // dragged onto it.
        self.main_rect.set(ctx.input(|i| i.viewport().inner_rect));
        let mut wins = std::mem::take(&mut self.windows);
        for w in &mut wins {
            let key = w.key;
            let mut flags = (false, false);
            self.as_window(w, |f| {
                let title = if f.last_title.is_empty() { "Folio".to_string() } else { f.last_title.clone() };
                let mut b = egui::ViewportBuilder::default().with_title(title).with_inner_size([1000.0, 1100.0]).with_min_inner_size([480.0, 420.0]).with_app_id("folio");
                if let Some(icon) = icon() {
                    b = b.with_icon(icon);
                }
                ctx.show_viewport_immediate(viewport_of(key), b, |ctx, class| {
                    if class == egui::ViewportClass::Embedded {
                        // No second window here (shouldn't happen on a
                        // desktop): back among the tabs.
                        flags.1 = true;
                        return;
                    }
                    if ctx.input(|i| i.viewport().close_requested()) {
                        if f.can_switch_tab() {
                            flags.0 = true;
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                            f.toast(ctx, tr("Finish saving or signing first"));
                        }
                    }
                    flags.1 |= f.ui_window_frame(ctx);
                });
                // Ctrl+W, or the reader closed its document.
                if !matches!(f.view, View::Reader) || f.reader.is_none() {
                    flags.0 = true;
                }
                if flags.0 || flags.1 {
                    f.remember_position();
                }
            });
            w.closed |= flags.0;
            w.back |= flags.1;
            if let Some(r) = &w.desk.reader {
                w.id = r.pdf_id.clone();
            }
        }
        for mut w in wins {
            if w.back && !self.can_switch_tab() {
                // The main window is saving or signing: in a moment.
                w.back = false;
                self.toast(ctx, tr("Finish saving or signing first"));
            }
            if !(w.closed || w.back) {
                self.windows.push(w);
                continue;
            }
            match w.desk.reader.take().filter(|r| w.back && r.page_count > 0) {
                // Back among the tabs, as it is: the main window puts its
                // own document aside and takes this one over on the engine.
                Some(r) => {
                    self.park_reader();
                    self.worker.set_seat(w.key);
                    self.worker.send(Req::Hand(0));
                    self.worker.set_seat(0);
                    self.add_tab(&r.pdf_id, &r.path, &r.name);
                    self.reader = Some(r);
                    self.view = View::Reader;
                    self.remember_tabs();
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
                }
                None => {
                    self.worker.set_seat(w.key);
                    self.worker.send(Req::Close);
                    self.worker.set_seat(0);
                }
            }
        }
    }

    /// A window's contents: the bar with its name, then the reader and
    /// whatever it has open over it. True when it asks to go back among the
    /// main window's tabs.
    fn ui_window_frame(&mut self, ctx: &egui::Context) -> bool {
        let pal = self.pal;
        // The wheel as it came, for turning pages (the main window has it
        // from `raw_input_hook`, which only sees its own input).
        self.wheel_raw = ctx.input(|i| {
            let (mut notches, mut pad) = (Vec2::ZERO, Vec2::ZERO);
            for e in &i.raw.events {
                if let egui::Event::MouseWheel { unit, delta, modifiers } = e {
                    if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
                        continue;
                    }
                    match unit {
                        egui::MouseWheelUnit::Point => pad += *delta,
                        _ => notches += *delta,
                    }
                }
            }
            (notches, pad)
        });
        let mut back = false;
        egui::TopBottomPanel::top(sid("window-bar"))
            .exact_height(BAR_H)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(10, 0)))
            .show_animated(ctx, !self.full, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon::button(ui, Icon::Minimize, 28.0, pal.txt_dim, pal.card_hov).on_hover_text(tr("Add to the tabs")).clicked() {
                        back = true;
                    }
                    ui.add_space(6.0);
                    back |= self.ui_window_tab(ui);
                });
            });
        self.ui_reader(ctx);
        self.ui_modals(ctx);
        self.ui_settings(ctx);
        self.ui_sign_pad(ctx);
        self.ui_signed_done(ctx);
        self.ui_toast(ctx);
        // The window's title: its document, flagged while it has highlights
        // not yet saved into the file.
        if let Some(r) = &self.reader {
            let title = format!("{}{} — Folio", if self.reader_unsaved() { "● " } else { "" }, one_line(&r.name));
            if title != self.last_title {
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
                self.last_title = title;
            }
        }
        back
    }

    /// The window's tab: the document's name, which can be dragged onto the
    /// main window to put it back among the tabs there. True when let go
    /// over it.
    fn ui_window_tab(&self, ui: &mut egui::Ui) -> bool {
        let pal = self.pal;
        let Some(r) = &self.reader else { return false };
        let name = one_line(&r.name);
        let room = ui.available_width() - 4.0;
        if room < 40.0 {
            return false;
        }
        let font = egui::FontId::proportional(13.0);
        let shown = fit_text(ui.painter(), &name, &font, (room - 24.0).min(320.0));
        let w = (ui.painter().layout_no_wrap(shown.clone(), font.clone(), pal.txt).size().x + 24.0).min(room);
        // On the left of the bar; the rest of it stays empty.
        let rest = ui.available_rect_before_wrap();
        let rect = Rect::from_min_size(Pos2::new(rest.left(), rest.center().y - 15.0), Vec2::new(w, 30.0));
        let resp = ui.interact(rect, sid("window-tab"), Sense::drag());
        if resp.hovered() || resp.dragged() {
            ui.painter().rect_filled(rect, CornerRadius::same(5), pal.card_hov);
        }
        ui.painter().text(Pos2::new(rect.left() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, &shown, font, pal.txt);
        // Marked like the tab on screen in the main window.
        let rule = Rect::from_center_size(Pos2::new(rect.center().x, ui.max_rect().bottom() - 1.0), Vec2::new(rect.width() - 8.0, 2.0));
        ui.painter().rect_filled(rule, CornerRadius::ZERO, pal.accent);
        if resp.dragged() {
            self.drag_hint(ui.ctx(), &name);
        }
        let back = resp.drag_stopped() && self.over_main(ui.ctx());
        let tip = if shown != name { format!("{name}\n{}", tr("Drag onto the main window to add it to the tabs")) } else { tr("Drag onto the main window to add it to the tabs").to_string() };
        resp.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(tip);
        back
    }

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
