//! Several documents open at once, as tabs in the title bar.
//!
//! The worker holds one open document; the others wait as tabs. A tab that
//! has been read keeps its reader (page, zoom, tool, undo history, search)
//! with its page images let go, and switching back opens the file again
//! and returns to the same spot. Highlights live in the library, so
//! nothing is lost when a tab closes.

use super::*;

/// An open document.
pub(super) struct Tab {
    pub(super) id: String,
    pub(super) path: String,
    pub(super) name: String,
    /// Its reader while another tab is showing (`None` for the tab on
    /// screen, and for a tab restored from last time and not opened yet).
    pub(super) parked: Option<Box<Reader>>,
}

/// Most tabs kept open; opening one more closes the one used longest ago.
const MAX_TABS: usize = 12;

/// What the tab strip asks for.
enum TabAct {
    Show(usize),
    Close(usize),
    Move(usize, usize),
    /// Into a window of its own.
    PopOut(usize),
}

/// How far below the strip a dragged tab must be let go to get a window of
/// its own.
const POP_OUT_DROP: f32 = 48.0;

/// Let go of what can be drawn again (pages, previews), stop any search, and
/// have the reader come back to its page once its file is opened again.
pub(super) fn rest(worker: &Worker, r: &mut Reader) {
    if !r.find.done {
        worker.send(Req::Search { path: r.path.clone(), query: String::new(), gen: r.find.gen + 1 });
        r.find.sent.clear();
        r.find.hits.clear();
        r.find.current = None;
    }
    r.find.gen += 1;
    r.restore_page = Some(r.current_page.max(1));
    r.page_count = 0;
    r.pages.clear();
    r.thumbs.clear();
    r.thumbs_requested.clear();
    r.selection = None;
    r.text_drag = None;
    r.text_resize = None;
    r.pending_delete = None;
    r.scroll_to = None;
    r.pending_zoom = None;
    r.glide = None;
    r.open_failed = None;
    r.view_top = None;
    r.book_drag = None;
    r.lever_grab = None;
    r.touch_sel = None;
}

impl Folio {
    /// Whether the document on screen can be put aside: not while it is
    /// being saved or signed.
    pub(super) fn can_switch_tab(&self) -> bool {
        self.reader.as_ref().is_none_or(|r| !r.saving && r.sign.is_none())
    }

    /// Put the reader on screen into its tab, letting go of what can be
    /// drawn again (pages, previews) and stopping any search.
    pub(super) fn park_reader(&mut self) {
        self.remember_position();
        let Some(mut r) = self.reader.take() else { return };
        rest(&self.worker, &mut r);
        let id = r.pdf_id.clone();
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            t.parked = Some(Box::new(r));
        }
        self.worker.send(Req::Close);
    }

    /// Make room for a document about to open in a new tab, and add it
    /// after the one on screen.
    pub(super) fn add_tab(&mut self, id: &str, path: &str, name: &str) {
        if self.mobile {
            // A phone shows one document at a time.
            self.tabs.retain(|t| t.id == id);
        }
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            t.path = path.to_string();
            t.name = name.to_string();
            return;
        }
        let at = self.reader.as_ref().and_then(|r| self.tabs.iter().position(|t| t.id == r.pdf_id)).map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(at, Tab { id: id.to_string(), path: path.to_string(), name: name.to_string(), parked: None });
        while self.tabs.len() > MAX_TABS {
            // The longest unread one that isn't this one or on screen.
            let on = self.reader.as_ref().map(|r| r.pdf_id.clone());
            let oldest = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| t.id != id && Some(&t.id) != on.as_ref())
                .min_by_key(|(_, t)| self.data.positions.get(&t.id).map_or(0, |p| p.opened))
                .map(|(i, _)| i);
            match oldest {
                Some(i) => {
                    self.tabs.remove(i);
                }
                None => break,
            }
        }
        self.remember_tabs();
    }

    /// Show tab `i`.
    pub(super) fn show_tab(&mut self, ctx: &egui::Context, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        if self.reader.as_ref().is_some_and(|r| r.pdf_id == t.id) {
            self.view = View::Reader;
            return;
        }
        if !self.can_switch_tab() {
            self.toast(ctx, tr("Finish saving or signing first"));
            return;
        }
        let (id, path, name) = (t.id.clone(), t.path.clone(), t.name.clone());
        if !std::path::Path::new(&path).exists() {
            self.toast(ctx, &trf!("“{name}” is no longer there", name = one_line(&name)));
            self.tabs.remove(i);
            self.remember_tabs();
            return;
        }
        let parked = self.tabs[i].parked.take();
        match parked {
            Some(r) => {
                self.park_reader();
                self.worker.send(Req::Open(r.path.clone()));
                self.reader = Some(*r);
                self.view = View::Reader;
            }
            None => self.open_reader_path(id, path, name),
        }
        self.remember_tabs();
    }

    /// Close tab `i`; closing the one on screen shows its neighbour, or
    /// the library when it was the last.
    pub(super) fn close_tab(&mut self, ctx: &egui::Context, i: usize) {
        let Some(t) = self.tabs.get(i) else { return };
        let on_screen = self.reader.as_ref().is_some_and(|r| r.pdf_id == t.id);
        if on_screen && !self.can_switch_tab() {
            self.toast(ctx, tr("Finish saving or signing first"));
            return;
        }
        if on_screen {
            self.remember_position();
            self.reader = None;
            self.worker.send(Req::Close);
        }
        self.tabs.remove(i);
        if on_screen {
            if self.tabs.is_empty() || !matches!(self.view, View::Reader) {
                self.view = View::Library;
            } else {
                let next = i.min(self.tabs.len() - 1);
                self.show_tab(ctx, next);
            }
        }
        self.remember_tabs();
    }

    /// Keep the open tabs for next time.
    pub(super) fn remember_tabs(&mut self) {
        // A window's one tab is not among the main window's.
        if DRAWING.load(std::sync::atomic::Ordering::Relaxed) != 0 {
            return;
        }
        let ids: Vec<String> = self.tabs.iter().map(|t| t.id.clone()).collect();
        if self.data.open_tabs != ids {
            self.data.open_tabs = ids;
            self.save();
        }
    }

    /// The tabs from last time, waiting to be opened.
    pub(super) fn restore_tabs(&mut self) {
        if self.mobile {
            return;
        }
        for id in self.data.open_tabs.clone() {
            if let Some(p) = self.data.pdfs.iter().find(|p| p.id == id && p.exists) {
                if !self.tabs.iter().any(|t| t.id == id) {
                    self.tabs.push(Tab { id: p.id.clone(), path: p.path.clone(), name: p.name.clone(), parked: None });
                }
            }
        }
    }

    /// Ctrl+Tab and Ctrl+Shift+Tab go through the tabs, Ctrl+W closes the
    /// one on screen, Ctrl+1…9 picks one.
    pub(super) fn tab_keys(&mut self, ctx: &egui::Context) {
        if self.tabs.is_empty() || self.mobile {
            return;
        }
        let cur = self.reader.as_ref().and_then(|r| self.tabs.iter().position(|t| t.id == r.pdf_id));
        let n = self.tabs.len();
        let (next, prev, close, pick) = ctx.input_mut(|i| {
            let next = i.consume_key(egui::Modifiers::COMMAND, egui::Key::Tab);
            let prev = i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::Tab);
            let close = i.consume_key(egui::Modifiers::COMMAND, egui::Key::W);
            let keys = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4, egui::Key::Num5, egui::Key::Num6, egui::Key::Num7, egui::Key::Num8, egui::Key::Num9];
            let pick = keys.iter().position(|k| i.consume_key(egui::Modifiers::COMMAND, *k));
            (next, prev, close, pick)
        });
        let in_reader = matches!(self.view, View::Reader);
        if next && n > 1 {
            self.show_tab(ctx, cur.map_or(0, |c| (c + 1) % n));
        } else if prev && n > 1 {
            self.show_tab(ctx, cur.map_or(n - 1, |c| (c + n - 1) % n));
        } else if close && in_reader {
            if let Some(c) = cur {
                self.close_tab(ctx, c);
            }
        } else if let Some(k) = pick {
            // Ctrl+9 is always the last, as in browsers.
            self.show_tab(ctx, if k == 8 { n - 1 } else { k.min(n - 1) });
        }
    }

    /// The tabs, in the title bar: each the document's name, a mark when it
    /// has unsaved highlights, and a close button. Drag one to reorder;
    /// middle-click closes. They share the width there is; when it's too
    /// little for all of them, the strip scrolls.
    pub(super) fn ui_tab_strip(&mut self, ui: &mut egui::Ui) {
        let room = ui.available_width();
        if self.tabs.is_empty() || room < 40.0 {
            return;
        }
        // Each tab as wide as its name (within limits); when they don't all
        // fit even at their narrowest, the strip scrolls and a button at its
        // end lists them all.
        let names: Vec<String> = self.tabs.iter().map(|t| self.tab_name(t)).collect();
        let font = egui::FontId::proportional(12.5);
        let natural: Vec<f32> = names.iter().map(|n| (ui.painter().layout_no_wrap(one_line(n), font.clone(), Color32::WHITE).size().x + TAB_PAD).clamp(TAB_MIN, TAB_MAX)).collect();
        let gaps = TAB_GAP * (names.len() - 1) as f32;
        let over = TAB_MIN * names.len() as f32 + gaps > room;
        let strip_room = if over { room - 32.0 } else { room };
        let widths = share_width(&natural, strip_room - gaps);
        egui::ScrollArea::horizontal()
            .id_salt("tab-strip")
            .max_width(strip_room)
            .auto_shrink([true, false])
            // Dragging a tab moves it; the wheel scrolls.
            .drag_to_scroll(false)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| self.ui_tab_row(ui, &names, &widths)));
        if over {
            self.ui_tab_list(ui, &names);
        }
    }

    /// The name a tab shows: the document's title as the library shows it.
    fn tab_name(&self, t: &Tab) -> String {
        self.data.pdfs.iter().find(|p| p.id == t.id).map_or_else(|| one_line(&t.name), |p| self.shown_name(p))
    }

    /// Every tab in a list, for when the strip is too narrow to show them.
    fn ui_tab_list(&mut self, ui: &mut egui::Ui, names: &[String]) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let on = if matches!(self.view, View::Reader) { self.reader.as_ref().map(|r| r.pdf_id.clone()) } else { None };
        let btn = icon::button(ui, Icon::Chevron, 26.0, pal.txt_dim, pal.card_hov).on_hover_text(trf!("All tabs ({n})", n = names.len()));
        let id = egui::Id::new("tab-list");
        if btn.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        let mut pick = None;
        egui::popup_below_widget(ui, id, &btn, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            ui.set_min_width(240.0);
            ui.set_max_width(340.0);
            for (i, (t, name)) in self.tabs.iter().zip(names).enumerate() {
                let active = on.as_deref() == Some(t.id.as_str());
                let font = egui::FontId::proportional(13.0);
                let shown = fit_text(ui.painter(), name, &font, 280.0);
                let r = menu_item_tinted(ui, &pal, Icon::File, &shown, None, active.then_some(pal.accent));
                let r = if shown != one_line(name) { r.on_hover_text(one_line(name)) } else { r };
                if r.clicked() {
                    pick = Some(i);
                }
            }
        });
        if let Some(i) = pick {
            self.show_tab(&ctx, i);
        }
    }

    fn ui_tab_row(&mut self, ui: &mut egui::Ui, names: &[String], widths: &[f32]) {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        let on = if matches!(self.view, View::Reader) { self.reader.as_ref().map(|r| r.pdf_id.clone()) } else { None };
        let n = self.tabs.len().min(names.len()).min(widths.len());
        let gap = TAB_GAP;
        ui.spacing_mut().item_spacing.x = gap;
        let h = ui.available_height().clamp(30.0, 44.0);
        let drag_id = egui::Id::new("tab-drag");
        let dragging: Option<usize> = ctx.data(|d| d.get_temp(drag_id));
        let mut act: Option<TabAct> = None;
        let mut rects = Vec::with_capacity(n);
        let font = egui::FontId::proportional(12.5);
        for i in 0..n {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(widths[i], h), Sense::click_and_drag());
            rects.push(rect);
            let t = &self.tabs[i];
            let name = &names[i];
            let active = on.as_deref() == Some(t.id.as_str());
            let hov = resp.hovered() || dragging == Some(i);
            // The one just chosen comes into view.
            let chosen = egui::Id::new("tab-shown");
            if active && ctx.data(|d| d.get_temp::<(String, usize)>(chosen)).is_none_or(|(id, k)| id != t.id || k != n) {
                ctx.data_mut(|d| d.insert_temp(chosen, (t.id.clone(), n)));
                ui.scroll_to_rect(rect, None);
            }
            // Animated: a tab lifts into place when it becomes the one on screen.
            let lift = ctx.animate_bool_with_time(egui::Id::new(("tab-on", &t.id)), active, super::motion(0.16));
            let hover = ctx.animate_bool_with_time(egui::Id::new(("tab-hov", &t.id)), hov, super::motion(0.12));
            // Plain text tabs, separated by hairlines. The one on screen is
            // marked by an accent rule along the bar's bottom edge, which
            // draws out from the middle when it is chosen.
            let body = rect;
            let p = ui.painter();
            if hover > 0.01 && lift < 0.99 {
                let r = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 7.0), Pos2::new(rect.right(), rect.bottom() - 7.0));
                p.rect_filled(r, CornerRadius::same(4), pal.card_hov.gamma_multiply(hover * (1.0 - lift)));
            }
            if lift > 0.01 {
                let rule = Rect::from_center_size(Pos2::new(rect.center().x, rect.bottom() - 1.0), Vec2::new((rect.width() - 8.0) * lift, 2.0));
                p.rect_filled(rule, CornerRadius::ZERO, pal.accent);
            }
            if i + 1 < n {
                let x = rect.right() + gap / 2.0;
                p.line_segment([Pos2::new(x, rect.top() + 13.0), Pos2::new(x, rect.bottom() - 13.0)], Stroke::new(1.0_f32, pal.border));
            }
            let unsaved = self.data.unsaved.contains(&t.id);
            let show_x = active || hov;
            let x_rect = Rect::from_center_size(Pos2::new(rect.right() - 14.0, body.center().y), Vec2::splat(18.0));
            let text_room = rect.width() - 24.0 - if show_x || unsaved { 22.0 } else { 0.0 };
            let shown = fit_text(p, name, &font, text_room.max(16.0));
            let color = if active { pal.txt } else { lerp_color(pal.txt_dim, pal.txt, hover * 0.7) };
            p.text(Pos2::new(rect.left() + 12.0, body.center().y), egui::Align2::LEFT_CENTER, &shown, font.clone(), color);
            let x_resp = ui.interact(x_rect, egui::Id::new(("tab-x", &t.id)), Sense::click());
            if show_x {
                if x_resp.hovered() {
                    p.rect_filled(x_rect, CornerRadius::same(5), pal.card_hov);
                }
                icon::draw(p, Icon::Close, x_rect.shrink(3.5), if x_resp.hovered() { pal.txt } else { pal.txt_dim });
            } else if unsaved {
                p.circle_filled(x_rect.center(), 3.5, pal.accent);
            }
            let tip = if unsaved { format!("{}\n{}", one_line(name), tr("Highlights not yet saved into the file")) } else { one_line(name) };
            if x_resp.on_hover_text(tr("Close tab (Ctrl+W)")).clicked() {
                act = Some(TabAct::Close(i));
            } else if resp.middle_clicked() {
                act = Some(TabAct::Close(i));
            } else if resp.clicked() {
                act = Some(TabAct::Show(i));
            }
            if resp.drag_started() {
                ctx.data_mut(|d| d.insert_temp(drag_id, i));
            }
            let pop = self.can_pop_out();
            resp.context_menu(|ui| {
                if pop && menu_item(ui, &pal, Icon::Window, tr("Open in new window"), None).clicked() {
                    act = Some(TabAct::PopOut(i));
                    ui.close_menu();
                }
                if menu_item(ui, &pal, Icon::Close, tr("Close tab"), Some("Ctrl+W")).clicked() {
                    act = Some(TabAct::Close(i));
                    ui.close_menu();
                }
            });
            let resp = resp.on_hover_cursor(if dragging.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::PointingHand });
            if dragging.is_none() && shown != one_line(name) || unsaved {
                resp.on_hover_text(tip);
            }
            let _ = now;
        }
        // Reorder while dragging: a tab takes the place it is held over.
        // Pulled well below the strip (or out of the window), it is let go
        // into a window of its own, as in a browser.
        if let Some(from) = dragging {
            let strip_bottom = rects.first().map_or(0.0, |r| r.bottom());
            let last_id = egui::Id::new("tab-drag-at");
            let at = ui.input(|i| i.pointer.latest_pos());
            if let Some(at) = at {
                ctx.data_mut(|d| d.insert_temp(last_id, at));
            }
            let last: Option<Pos2> = at.or_else(|| ctx.data(|d| d.get_temp(last_id)));
            let off = last.is_none_or(|p| p.y > strip_bottom + POP_OUT_DROP || !ctx.screen_rect().contains(p));
            let pop = self.can_pop_out() && off;
            if let (true, Some(p)) = (pop, at) {
                // Say what letting go will do.
                let name = &names[from];
                let font = egui::FontId::proportional(12.5);
                let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("tab-pop-hint")));
                let text = fit_text(&painter, name, &font, 220.0);
                let hint = tr("Release to open in a new window");
                let hint_font = egui::FontId::proportional(11.5);
                let w = painter.layout_no_wrap(text.clone(), font.clone(), pal.txt).size().x.max(painter.layout_no_wrap(hint.to_string(), hint_font.clone(), pal.txt_dim).size().x) + 44.0;
                let card = Rect::from_min_size(p + Vec2::new(14.0, 10.0), Vec2::new(w, 46.0));
                painter.rect_filled(card, CornerRadius::same(6), pal.card);
                painter.rect_stroke(card, CornerRadius::same(6), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                icon::draw(&painter, Icon::Window, Rect::from_center_size(Pos2::new(card.left() + 18.0, card.center().y), Vec2::splat(16.0)), pal.accent);
                painter.text(Pos2::new(card.left() + 34.0, card.top() + 15.0), egui::Align2::LEFT_CENTER, text, font, pal.txt);
                painter.text(Pos2::new(card.left() + 34.0, card.top() + 32.0), egui::Align2::LEFT_CENTER, hint, hint_font, pal.txt_dim);
            } else if let Some(px) = at.map(|p| p.x) {
                if let Some(to) = rects.iter().position(|r| px >= r.left() && px <= r.right()) {
                    if to != from {
                        act = Some(TabAct::Move(from, to));
                    }
                }
            }
            if ui.input(|i| !i.pointer.any_down()) {
                ctx.data_mut(|d| {
                    d.remove::<usize>(drag_id);
                    d.remove::<Pos2>(last_id);
                });
                if pop {
                    act = Some(TabAct::PopOut(from));
                }
                self.remember_tabs();
            }
        }
        match act {
            Some(TabAct::Show(i)) => self.show_tab(&ctx, i),
            Some(TabAct::Close(i)) => self.close_tab(&ctx, i),
            Some(TabAct::PopOut(i)) => self.pop_out_tab(&ctx, i),
            Some(TabAct::Move(from, to)) => {
                let t = self.tabs.remove(from);
                self.tabs.insert(to, t);
                ctx.data_mut(|d| d.insert_temp(drag_id, to));
            }
            None => {}
        }
    }
}

/// Room around a tab's name: its left margin, the close button and a gap.
const TAB_PAD: f32 = 12.0 + 22.0 + 14.0;
const TAB_MIN: f32 = 84.0;
const TAB_MAX: f32 = 210.0;
const TAB_GAP: f32 = 2.0;

/// Widths for tabs that would like `want` each, in `room` in all: as they
/// are if they fit, else the widest ones give way first, down to the least
/// a tab may have.
fn share_width(want: &[f32], room: f32) -> Vec<f32> {
    if want.iter().sum::<f32>() <= room {
        return want.to_vec();
    }
    // The cap at which the capped widths add up to the room.
    let (mut lo, mut hi) = (TAB_MIN, TAB_MAX);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if want.iter().map(|w| w.min(mid)).sum::<f32>() > room {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    want.iter().map(|w| w.min(lo).floor()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_tabs_give_way_first() {
        assert_eq!(share_width(&[100.0, 150.0], 400.0), vec![100.0, 150.0]);
        let w = share_width(&[100.0, 200.0, 200.0], 400.0);
        assert_eq!(w[0], 100.0);
        assert!(w[1] <= 150.0 && w[1] >= 148.0);
        // Never under the least a tab may have; the strip scrolls instead.
        assert!(share_width(&[200.0; 10], 300.0).iter().all(|w| *w >= TAB_MIN));
    }
}

/// A colour part way from `a` to `b`.
pub(super) fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}
