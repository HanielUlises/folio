//! A document's menu in the library (right click, or the ⋮ on its card),
//! picking several documents at once, the library's back and forward, and
//! reading files again after they changed outside Folio.
//!
//! The menu is drawn once, over everything, rather than from the card: it
//! stays put while the cards behind it move or go. Topics and tags ticked in
//! it are only a draft until "Apply", which also closes it.

use super::*;

/// Widest the menu gets, and tallest (it scrolls past that).
const MENU_W: f32 = 280.0;
const MENU_H: f32 = 620.0;
/// The menu's bottom row, with "Apply".
const FOOT_H: f32 = 40.0;
/// Most steps "Back" remembers.
const MAX_STEPS: usize = 60;

/// The menu, while it's open.
pub(super) struct CardMenu {
    /// The documents it acts on.
    pub(super) ids: Vec<String>,
    at: Pos2,
    /// Opened this very frame: the click that opened it isn't one outside.
    new: bool,
    /// Topics and tags switched on or off, not applied yet.
    topics: HashMap<String, bool>,
    tags: HashMap<String, bool>,
}

/// Where the library has been, for Back and Forward.
#[derive(Default)]
pub(super) struct Steps {
    seen: Vec<(Filter, LibLayout)>,
    at: usize,
    /// Back left this document for the library: Forward returns to it.
    doc: Option<String>,
}

/// How many of the chosen documents have something.
#[derive(Clone, Copy, PartialEq)]
enum Has {
    None,
    Some,
    All,
}

fn has(n: usize, of: usize) -> Has {
    match n {
        0 => Has::None,
        n if n == of => Has::All,
        _ => Has::Some,
    }
}

/// Put in or take out `id`, once.
fn set_id(list: &mut Vec<String>, id: &str, on: bool) {
    if !on {
        list.retain(|x| x != id);
    } else if !list.iter().any(|x| x == id) {
        list.push(id.to_string());
    }
}

/// A topic's or tag's row. Switching it records the new state in `draft`, or
/// takes the record out when that's how it already was.
fn draft_row(ui: &mut egui::Ui, pal: &Pal, ic: Icon, color: Color32, label: &str, depth: usize, id: &str, was: Has, draft: &mut HashMap<String, bool>) {
    let now = draft.get(id).map_or(was, |on| if *on { Has::All } else { Has::None });
    let resp = menu_check_in(ui, pal, ic, color, label, now == Has::All, depth);
    if now == Has::Some {
        // Some of the documents have it: a dash in the box.
        let c = Pos2::new(resp.rect.right() - 18.0, resp.rect.center().y);
        ui.painter().hline(c.x - 4.0..=c.x + 4.0, c.y, Stroke::new(2.0_f32, pal.accent));
    }
    if resp.clicked() {
        let on = now != Has::All;
        if was == if on { Has::All } else { Has::None } {
            draft.remove(id);
        } else {
            draft.insert(id.to_string(), on);
        }
    }
}

impl Folio {
    /// Open the menu at `at` for `id`, or for every chosen document when it
    /// is one of them.
    pub(super) fn open_card_menu(&mut self, id: &str, at: Pos2) {
        if !self.selected.contains(id) {
            self.selected.clear();
        }
        let mut ids: Vec<String> = self.data.pdfs.iter().filter(|p| self.selected.contains(&p.id)).map(|p| p.id.clone()).collect();
        if ids.is_empty() {
            ids.push(id.to_string());
        }
        self.card_menu = Some(CardMenu { ids, at, new: true, topics: HashMap::new(), tags: HashMap::new() });
    }

    /// Ctrl+click: choose a document, or leave it out again.
    pub(super) fn toggle_selected(&mut self, id: &str) {
        if !self.selected.remove(id) {
            self.selected.insert(id.to_string());
        }
    }

    /// Draw the menu, if it's open, and do what is asked of it.
    pub(super) fn ui_card_menu(&mut self, ctx: &egui::Context) {
        let Some(mut m) = self.card_menu.take() else { return };
        let pal = self.pal;
        let docs: Vec<PdfEntry> = self.data.pdfs.iter().filter(|p| m.ids.contains(&p.id)).cloned().collect();
        if docs.is_empty() || !matches!(self.view, View::Library) {
            return;
        }
        let one = (docs.len() == 1).then(|| docs[0].clone());
        let screen = ctx.screen_rect();
        let list_h = (screen.height() - 16.0 - FOOT_H - 14.0).min(MENU_H).max(80.0);
        let (mut close, mut apply) = (false, false);

        let area = egui::Area::new(egui::Id::new("card-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(m.at)
            .constrain_to(screen.shrink(8.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.panel)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(6))
                    .shadow(egui::Shadow { offset: [0, 4], blur: 16, spread: 0, color: Color32::from_black_alpha(70) })
                    .show(ui, |ui| {
                        ui.set_width(MENU_W);
                        ui.spacing_mut().item_spacing.y = 1.0;
                        // A bar that shows there is more below.
                        ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
                        ui.spacing_mut().scroll.foreground_color = true;
                        let mut list = egui::ScrollArea::vertical().id_salt("card-menu-scroll").max_height(list_h).auto_shrink([false, true]);
                        if m.new {
                            // Each time from the top.
                            list = list.vertical_scroll_offset(0.0);
                        }
                        list.show(ui, |ui| {
                            close |= self.card_menu_rows(ui, &docs, one.as_ref(), &mut m, &mut apply);
                        });
                        menu_rule(ui, &pal);
                        let changed = !m.topics.is_empty() || !m.tags.is_empty();
                        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), FOOT_H - 10.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (fill, text) = if changed { (pal.accent, pal.on_accent) } else { (pal.card, pal.txt_dim) };
                            let b = egui::Button::new(egui::RichText::new(tr("Apply")).color(text).strong()).fill(fill).min_size(Vec2::new(84.0, 28.0)).corner_radius(CornerRadius::same(7));
                            apply |= ui.add_enabled(changed, b).clicked();
                            let b = egui::Button::new(egui::RichText::new(tr("Cancel")).color(pal.txt)).min_size(Vec2::new(84.0, 28.0)).corner_radius(CornerRadius::same(7));
                            close |= ui.add(b).clicked();
                        });
                        apply |= changed && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    });
            });

        let outside = ctx.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        close |= outside && !m.new;
        close |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if apply {
            for p in self.data.pdfs.iter_mut().filter(|p| m.ids.contains(&p.id)) {
                m.topics.iter().for_each(|(id, on)| set_id(&mut p.topic_ids, id, *on));
                m.tags.iter().for_each(|(id, on)| set_id(&mut p.tag_ids, id, *on));
            }
            self.selected.clear();
            self.save();
        }
        if !close && !apply {
            m.new = false;
            self.card_menu = Some(m);
        }
        if close || apply {
            ctx.request_repaint();
        }
    }

    /// The menu's rows. Returns whether one of them closes it.
    fn card_menu_rows(&mut self, ui: &mut egui::Ui, docs: &[PdfEntry], one: Option<&PdfEntry>, m: &mut CardMenu, apply: &mut bool) -> bool {
        let pal = self.pal;
        let ctx = ui.ctx().clone();
        let mut close = false;
        if let Some(pdf) = one {
            if menu_item(ui, &pal, Icon::Book, tr("Open"), None).clicked() {
                self.open_reader(pdf);
                close = true;
            }
            if self.can_pop_out() && pdf.exists && menu_item(ui, &pal, Icon::Window, tr("Open in new window"), None).clicked() {
                self.open_window(&ctx, pdf.id.clone(), pdf.path.clone(), self.shown_name(pdf));
                close = true;
            }
            if menu_item(ui, &pal, Icon::Rename, tr("Rename"), None).clicked() {
                self.start_rename(pdf);
                close = true;
            }
            if menu_item(ui, &pal, Icon::Copy, tr("Copy file"), None).on_hover_text(tr("Paste it into a chat, an email or a folder")).clicked() {
                self.share_pdf(&ctx, &pdf.id, &pdf.path, true);
                close = true;
            }
            if menu_item(ui, &pal, Icon::Open, tr("Show in folder"), None).clicked() {
                self.share_pdf(&ctx, &pdf.id, &pdf.path, false);
                close = true;
            }
            if menu_item(ui, &pal, Icon::Similar, tr("Similar documents"), None).on_hover_text(tr("Documents about the same things, by what they say")).clicked() {
                self.show_similar(&ctx, &pdf.id);
                close = true;
            }
        } else {
            menu_heading(ui, &pal, &trf!("{n} documents", n = docs.len()));
        }
        if menu_item(ui, &pal, Icon::Refresh, tr("Refresh"), None).on_hover_text(tr("Read the file again, in case it changed")).clicked() {
            self.refresh_docs(&ctx, &m.ids);
            close = true;
        }
        if let Some(pdf) = one.filter(|p| self.last_read(&p.id) > 0) {
            if menu_item(ui, &pal, Icon::Recent, tr("Remove from Continue reading"), None).clicked() {
                self.forget_recent(&ctx, &pdf.id);
                close = true;
            }
        }
        menu_rule(ui, &pal);
        menu_heading(ui, &pal, tr("Topics"));
        // A document can belong to several topics at once.
        for row in self.data.topic_tree(false) {
            let Some(t) = self.data.topic(&row.id) else { continue };
            let was = has(docs.iter().filter(|p| p.in_topic(&t.id)).count(), docs.len());
            draft_row(ui, &pal, Icon::Folder, parse_hex(&t.color), &t.name, row.depth, &t.id, was, &mut m.topics);
        }
        if menu_item_tinted(ui, &pal, Icon::Plus, tr("New topic…"), None, Some(pal.accent)).clicked() {
            // What was ticked so far is kept.
            *apply = true;
            self.start_new_topic(None);
            self.pending_topic_pdfs = m.ids.clone();
        }
        if !self.data.tags.is_empty() {
            menu_rule(ui, &pal);
            menu_heading(ui, &pal, tr("Tags"));
            for t in &self.data.tags {
                let was = has(docs.iter().filter(|p| p.tag_ids.contains(&t.id)).count(), docs.len());
                draft_row(ui, &pal, Icon::Tag, parse_hex(&t.color), &t.name, 0, &t.id, was, &mut m.tags);
            }
        }
        menu_rule(ui, &pal);
        if menu_item_tinted(ui, &pal, Icon::Trash, tr("Remove from library"), None, Some(DANGER)).clicked() {
            self.confirm = Some(Confirm::RemovePdfs(m.ids.clone()));
            close = true;
        }
        close
    }

    // ── Refresh ─────────────────────────────────────────────────────────────

    /// Read these documents' files again: whether they are there, their size,
    /// cover and text, and the pages if one is open.
    pub(super) fn refresh_docs(&mut self, ctx: &egui::Context, ids: &[String]) {
        let mut missing = Vec::new();
        for p in self.data.pdfs.iter_mut().filter(|p| ids.contains(&p.id)) {
            let meta = std::fs::metadata(&p.path).ok();
            p.exists = meta.is_some();
            match meta {
                Some(meta) => p.size = meta.len(),
                None => missing.push(one_line(&p.name)),
            }
            engine::forget_cover(&p.path);
            self.covers.remove(&p.id);
            self.fresh.remove(&p.id);
        }
        self.index.retain(|id| !ids.iter().any(|x| x == id));
        self.save();
        // The one in the reader; those in other tabs are read again when
        // they are shown.
        if self.reader.as_ref().is_some_and(|r| ids.contains(&r.pdf_id)) && !self.reload_reader(ctx) {
            return;
        }
        match missing.as_slice() {
            [] => self.notify(ctx, ToastKind::Success, tr("Up to date"), None),
            [name] => self.notify(ctx, ToastKind::Error, tr("File not found"), Some(name.clone())),
            _ => self.notify(ctx, ToastKind::Error, tr("Files not found"), Some(missing.join(", "))),
        }
    }

    /// Open the reader's file again where it was, keeping its zoom, tool and
    /// highlights. Says so and returns false when it can't.
    fn reload_reader(&mut self, ctx: &egui::Context) -> bool {
        if !self.can_switch_tab() {
            self.toast(ctx, tr("Finish saving or signing first"));
            return false;
        }
        let Some(r) = &self.reader else { return false };
        if !std::path::Path::new(&r.path).is_file() {
            let path = r.path.clone();
            self.notify(ctx, ToastKind::Error, tr("File not found"), Some(path));
            return false;
        }
        if r.page_count == 0 && r.open_failed.is_none() {
            // Still opening: it's being read right now.
            return true;
        }
        // Pages that scroll come back to the exact spot, not the page's top.
        let spot = (!r.book && !r.flow && r.page_count > 0).then_some(r.scroll_offset);
        self.remember_position();
        let Some(r) = &mut self.reader else { return false };
        tabs::rest(&self.worker, r);
        r.reload_at = spot;
        self.worker.send(Req::Close);
        self.worker.send(Req::Open(r.path.clone()));
        true
    }

    /// F5: the open document, or in the library the chosen ones, or else all
    /// of those on this shelf.
    pub(super) fn refresh(&mut self, ctx: &egui::Context) {
        let ids: Vec<String> = match self.view {
            View::Reader => self.reader.iter().map(|r| r.pdf_id.clone()).collect(),
            View::Library if !self.selected.is_empty() => self.selected.iter().cloned().collect(),
            View::Library => self.filtered_pdfs().into_iter().map(|p| p.id).collect(),
            View::Lab => return,
        };
        if !ids.is_empty() {
            self.refresh_docs(ctx, &ids);
        }
    }

    // ── Back and forward ────────────────────────────────────────────────────

    /// Note the shelf on screen when it's a new one.
    pub(super) fn track_steps(&mut self) {
        let now = (self.filter.clone(), self.lib_layout);
        let s = &mut self.steps;
        if s.seen.get(s.at) == Some(&now) {
            return;
        }
        s.seen.truncate(s.at + 1);
        s.seen.push(now);
        if s.seen.len() > MAX_STEPS {
            s.seen.remove(0);
        }
        s.at = s.seen.len() - 1;
        s.doc = None;
        self.selected.clear();
    }

    /// The next step back (-1) or forward (1) whose topic, tag or document
    /// still exists.
    fn step_to(&self, dir: isize) -> Option<usize> {
        let s = &self.steps;
        let mut i = s.at;
        loop {
            i = i.checked_add_signed(dir)?;
            let (f, _) = s.seen.get(i)?;
            let there = match f {
                Filter::Topic(id) => self.data.topic(id).is_some(),
                Filter::Tag(id) => self.data.tag(id).is_some(),
                Filter::Similar(id) => self.data.pdfs.iter().any(|p| &p.id == id),
                _ => true,
            };
            if there && s.seen.get(s.at) != s.seen.get(i) {
                return Some(i);
            }
        }
    }

    /// The document Forward returns to, if it's still open.
    fn step_doc(&self) -> bool {
        self.steps.doc.is_some() && self.reader.as_ref().map(|r| &r.pdf_id) == self.steps.doc.as_ref()
    }

    /// Whether Back and Forward lead anywhere from the library.
    pub(super) fn can_step(&self) -> (bool, bool) {
        (self.step_to(-1).is_some(), self.step_doc() || self.step_to(1).is_some())
    }

    /// Go back (-1) or forward (1). In a document, Back returns from a link
    /// followed, then to the library.
    pub(super) fn step(&mut self, dir: isize) {
        match self.view {
            View::Reader if dir < 0 => {
                if let Some(r) = &mut self.reader {
                    if let Some(page) = r.link_back.take() {
                        r.scroll_to = Some((page, 0.0));
                        return;
                    }
                }
                self.steps.doc = self.reader.as_ref().map(|r| r.pdf_id.clone());
                self.close_reader_view();
            }
            View::Library if dir > 0 && self.step_doc() => {
                self.steps.doc = None;
                self.view = View::Reader;
            }
            View::Library => {
                if let Some(i) = self.step_to(dir) {
                    self.steps.at = i;
                    (self.filter, self.lib_layout) = self.steps.seen[i].clone();
                    self.selected.clear();
                }
            }
            View::Lab if dir < 0 => self.view = View::Library,
            _ => {}
        }
    }

    /// Alt+← and Alt+→ (or a mouse's side buttons) go back and forward; F5
    /// or Ctrl+R refreshes; Escape lets go of the chosen documents.
    pub(super) fn step_keys(&mut self, ctx: &egui::Context) {
        if self.modal_open() || self.browser.is_some() {
            return;
        }
        let typing = ctx.wants_keyboard_input();
        let (back, forward, refresh) = ctx.input_mut(|i| {
            let side = |b| i.pointer.button_pressed(b);
            let (b, f) = (side(egui::PointerButton::Extra1), side(egui::PointerButton::Extra2));
            (
                b || (!typing && i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft)),
                f || (!typing && i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight)),
                i.consume_key(egui::Modifiers::NONE, egui::Key::F5) || i.consume_key(egui::Modifiers::COMMAND, egui::Key::R),
            )
        });
        if back {
            self.step(-1);
        } else if forward {
            self.step(1);
        }
        if refresh {
            self.refresh(ctx);
        }
        if !self.selected.is_empty() && matches!(self.view, View::Library) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.selected.clear();
        }
    }
}
