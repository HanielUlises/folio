//! The touch layout, for phones (Android, or `FOLIO_MOBILE=1` on a desktop).
//!
//! The library becomes a single column: filter chips, a "Continue reading"
//! strip and a two- or three-column cover grid. The reader gets a compact top
//! bar, a thumb-reachable tool bar at the bottom, and the contents / pages /
//! highlights panel as a sheet that slides over the page.

use super::*;

/// What the touch bars asked the reader to do this frame.
#[derive(Default)]
pub(super) struct ReaderActions {
    pub save: bool,
    pub save_copy: bool,
    pub close: bool,
    pub find: bool,
    pub undo: bool,
    pub redo: bool,
    pub copy: bool,
    pub fit: Option<Fit>,
    /// An EPUB's type a step smaller (-1) or bigger (1).
    pub type_step: i32,
    /// Turn the pages a quarter: 1 clockwise, -1 back.
    pub rotate: i32,
    pub tone: Option<Tone>,
    pub book: Option<bool>,
    pub share: bool,
    pub sign: bool,
    pub refresh: bool,
    /// Enter (true) or leave full screen: a desktop window only.
    pub full: Option<bool>,
}

/// Height of the touch top bar.
pub(super) const TOP_H: f32 = 54.0;
/// Height of the reader's bottom tool bar.
const BOTTOM_H: f32 = 60.0;

/// A round icon button sized for a fingertip (44pt target).
fn touch_icon(ui: &mut egui::Ui, pal: &Pal, ic: Icon, color: Color32, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
    if active {
        ui.painter().rect_filled(rect.shrink(2.0), CornerRadius::same(12), pal.accent.gamma_multiply(0.25));
    } else if resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect.shrink(2.0), CornerRadius::same(12), pal.card_hov);
    }
    icon::draw(ui.painter(), ic, rect.shrink(11.0), if active { pal.accent } else { color });
    resp
}

impl Folio {
    /// Space taken by the system's status and navigation bars, in points.
    pub(super) fn safe_insets(&self, ctx: &egui::Context) -> (f32, f32) {
        let (t, _) = platform::system_bar_px();
        (t / ctx.pixels_per_point(), bottom_inset(ctx))
    }

    /// The screen minus the system bars.
    pub(super) fn safe_rect(&self, ctx: &egui::Context) -> Rect {
        let (t, b) = self.safe_insets(ctx);
        let s = ctx.screen_rect();
        Rect::from_min_max(s.min + Vec2::new(0.0, t), s.max - Vec2::new(0.0, b))
    }

    // ── Library ─────────────────────────────────────────────────────────────

    pub(super) fn ui_mobile_library(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let mut want_open = false;
        let mut want_add = false;
        let mut want_export = false;

        egui::TopBottomPanel::top("m-top")
            .exact_height(TOP_H)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin { left: 16, right: 6, top: 0, bottom: 0 }))
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(tex) = &self.logo {
                        let h = 26.0;
                        ui.add(egui::Image::new((tex.id(), Vec2::new(h * tex.aspect_ratio(), h))).tint(pal.accent));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if touch_icon(ui, &pal, Icon::DotsV, pal.txt, false).clicked() {
                            self.m_menu = Some(MMenu::Library);
                        }
                        if touch_icon(ui, &pal, Icon::Search, pal.txt, self.m_search).clicked() {
                            self.m_search = !self.m_search;
                            self.m_search_focus = self.m_search;
                            if !self.m_search {
                                self.search.clear();
                            }
                        }
                    });
                });
            });

        if self.m_search {
            egui::TopBottomPanel::top("m-search")
                .exact_height(52.0)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin { left: 14, right: 14, top: 4, bottom: 10 }))
                .show(ctx, |ui| {
                    let resp = ui.add_sized(
                        Vec2::new(ui.available_width(), 38.0),
                        egui::TextEdit::singleline(&mut self.search)
                            .id(egui::Id::new("m-search-box"))
                            .vertical_align(egui::Align::Center)
                            .margin(egui::Margin::symmetric(12, 0))
                            .hint_text(egui::RichText::new(tr("Search")).color(pal.txt_dim.gamma_multiply(0.6))),
                    );
                    if self.m_search_focus {
                        resp.request_focus();
                        self.m_search_focus = false;
                    }
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin { left: 14, right: 14, top: 12, bottom: 0 }))
            .show(ctx, |ui| {
                if self.data.pdfs.is_empty() {
                    self.ui_welcome(ui, ctx);
                    return;
                }
                self.shelf_transition(ui);
                if self.lib_layout == LibLayout::Graph && matches!(self.filter, Filter::All) {
                    let mut close = false;
                    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 44.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                        icon::draw(ui.painter(), Icon::Graph, r, pal.txt_dim);
                        ui.label(egui::RichText::new(tr("Topic graph")).color(pal.txt).size(15.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = touch_icon(ui, &pal, Icon::Close, pal.txt_dim, false).clicked();
                        });
                    });
                    ui.add_space(6.0);
                    let r = ui.available_rect_before_wrap();
                    let bottom = bottom_inset(ui.ctx());
                    // Edge to edge across; above the system bar at the bottom.
                    ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(r.min, Pos2::new(r.right(), r.bottom() - bottom))), |ui| self.ui_graph(ui, 14.0, 0.0));
                    if close {
                        self.lib_layout = LibLayout::Grouped;
                    }
                    return;
                }
                egui::ScrollArea::vertical().id_salt("m-lib").auto_shrink([false, false]).show(ui, |ui| {
                    self.ui_mobile_filters(ui);
                    ui.add_space(14.0);
                    let pdfs = self.filtered_pdfs();
                    if matches!(self.filter, Filter::All) && self.search.is_empty() {
                        self.ui_organize_offer(ui);
                        self.ui_mobile_continue(ui);
                    }
                    if pdfs.is_empty() {
                        ui.add_space(50.0);
                        let mut clear = false;
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new(if self.search.is_empty() { tr("Nothing here yet") } else { tr("No matches") }).color(pal.txt).size(15.0));
                            if !self.search.is_empty() {
                                ui.add_space(14.0);
                                clear = super::settings::button(ui, &pal, Icon::Close, tr("Clear search"), 46.0).clicked();
                            }
                        });
                        if clear {
                            self.search.clear();
                        }
                        return;
                    }
                    let title = match &self.filter {
                        Filter::All => tr("All documents").to_string(),
                        Filter::Unsorted => tr("Unsorted").to_string(),
                        Filter::Reading => tr("Continue reading").to_string(),
                        Filter::Topic(id) => self.data.topic_path(id),
                        Filter::Tag(id) => self.data.tag(id).map(|t| t.name.clone()).unwrap_or_default(),
                        Filter::Similar(id) => self.similar_title(id),
                    };
                    let mut rename_topic = None;
                    let row_w = ui.available_width();
                    ui.allocate_ui_with_layout(Vec2::new(row_w, 44.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let topic = if let Filter::Topic(id) = &self.filter { Some(id.clone()) } else { None };
                        let title = fit_text(ui.painter(), &title, &egui::FontId::proportional(15.0), ui.available_width() - if topic.is_some() { 90.0 } else { 40.0 });
                        let t = ui.add(egui::Label::new(egui::RichText::new(title).color(pal.txt).size(15.0).strong()).sense(if topic.is_some() { Sense::click() } else { Sense::hover() }));
                        ui.label(egui::RichText::new(pdfs.len().to_string()).color(pal.txt_dim).size(13.0));
                        // In a topic: its name and a pencil both rename it.
                        if let Some(id) = topic {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let (r, pen) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
                                icon::draw(ui.painter(), Icon::Rename, Rect::from_center_size(r.center(), Vec2::splat(18.0)), pal.txt_dim.gamma_multiply(0.8));
                                if pen.clicked() || t.clicked() {
                                    rename_topic = Some(id);
                                }
                            });
                        }
                    });
                    if let Some(id) = rename_topic {
                        self.start_topic_rename(&id);
                    }
                    ui.add_space(10.0);
                    if self.data.m_layout == 2 {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for pdf in &pdfs {
                            self.ui_list_row(ui, pdf);
                        }
                    } else {
                        // Two columns, or three smaller ones (more on a
                        // tablet), all the same width.
                        let compact = self.data.m_layout == 1;
                        let gap = if compact { 8.0 } else { 12.0 };
                        let avail = ui.available_width();
                        let (least, want) = if compact { (3, 104.0) } else { (2, 150.0) };
                        let cols = (((avail + gap) / (want + gap)).floor() as usize).max(least);
                        let card_w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).floor();
                        let cover_h = card_w / 0.707;
                        for row in pdfs.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for pdf in row {
                                    self.ui_card(ui, ctx, pdf, card_w, cover_h, "m");
                                }
                            });
                            ui.add_space(gap);
                        }
                    }
                    // Room for the last row to come out from under the
                    // floating button (and above the system bar).
                    ui.add_space(FAB + 24.0 + 16.0 + bottom_inset(ui.ctx()));
                });
            });

        // Floating "add" button, bottom right.
        let screen = self.safe_rect(ctx);
        if !self.data.pdfs.is_empty() {
            egui::Area::new(egui::Id::new("m-fab"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.right_bottom() - Vec2::new(16.0 + 58.0, 24.0 + 58.0))
                .show(ctx, |ui| {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(58.0), Sense::click());
                    let p = ui.painter();
                    p.circle_filled(rect.center() + Vec2::new(0.0, 3.0), 29.0, Color32::from_black_alpha(70));
                    p.circle_filled(rect.center(), 29.0, if resp.is_pointer_button_down_on() { pal.accent.gamma_multiply(0.85) } else { pal.accent });
                    icon::draw(p, Icon::Plus, rect.shrink(16.0), pal.on_accent);
                    if resp.clicked() {
                        want_add = true;
                    }
                });
        }

        // The ⋮ and card sheets, before Back is handled below.
        match self.m_menu.clone() {
            Some(MMenu::Library) => {
                let (dismiss, act) = self.ui_mobile_lib_menu(ctx);
                if dismiss || act.is_some() {
                    self.m_menu = None;
                }
                match act {
                    Some(LibAction::Open) => want_open = true,
                    Some(LibAction::Add) => want_add = true,
                    Some(LibAction::Export) => want_export = true,
                    Some(LibAction::Import) => self.import_dialog(ctx),
                    Some(LibAction::Settings) => self.settings_open = true,
                    Some(LibAction::Organize) => self.start_organize(),
                    Some(LibAction::Lab) => self.view = View::Lab,
                    Some(LibAction::Graph) => {
                        self.filter = Filter::All;
                        self.lib_layout = LibLayout::Graph;
                    }
                    #[cfg(feature = "drive")]
                    Some(LibAction::Drive) => self.drive_click(ctx),
                    #[cfg(not(feature = "drive"))]
                    Some(LibAction::Drive) => {}
                    None => {}
                }
            }
            Some(MMenu::Card(id)) => self.ui_mobile_card_menu(ctx, &id),
            Some(MMenu::Topic(id)) => self.ui_mobile_topic_menu(ctx, &id),
            _ => {}
        }
        if want_open {
            self.open_dialog(ctx);
        }
        if want_add {
            self.add_dialog(ctx);
        }
        if want_export {
            self.export_library(ctx);
        }
        // Back (Escape on Android): close search, then clear the filter, then
        // leave the app as Android users expect.
        if self.browser.is_none() && !self.modal_open() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.m_search {
                self.m_search = false;
                self.search.clear();
            } else if self.lib_layout == LibLayout::Graph {
                self.lib_layout = LibLayout::Grouped;
            } else if !matches!(self.filter, Filter::All) {
                self.filter = Filter::All;
            } else {
                platform::move_to_background();
            }
        }
    }

    /// Filter chips: All, Unsorted, then topics and tags, in a sideways strip.
    fn ui_mobile_filters(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let mut set = None;
        let mut rename: Option<String> = None;
        // The filter changed since last drawn (here or elsewhere): bring its
        // chip into view, so a topic far along the strip isn't left hidden.
        let seen_id = egui::Id::new("m-chips-filter");
        // Asked for over a few passes: the first may only measure the strip
        // (egui discards it), and a request made then is lost.
        let pass = ui.ctx().cumulative_pass_nr();
        let since = match ui.ctx().data(|d| d.get_temp::<(Filter, u64)>(seen_id)) {
            Some((f, at)) if f == self.filter => at,
            _ => pass,
        };
        ui.ctx().data_mut(|d| d.insert_temp(seen_id, (self.filter.clone(), since)));
        let changed = pass - since < 4;
        if changed {
            ui.ctx().request_repaint();
        }
        let reveal = |r: &egui::Response, active: bool| {
            if active && changed {
                r.scroll_to_me(Some(egui::Align::Center));
            }
        };
        // Where each chip ended last time, from the strip's start: a chip
        // the right edge would cut through is left out of sight whole (the
        // chevron says there's more), never shown cut mid-word.
        let edges_id = egui::Id::new("m-chips-edges");
        let last_edges: Vec<f32> = ui.ctx().data(|d| d.get_temp(edges_id)).unwrap_or_default();
        let mut edges: Vec<f32> = Vec::new();
        let out = egui::ScrollArea::horizontal().id_salt("m-chips").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            let start = ui.max_rect().left();
            let clip = ui.clip_rect();
            if last_edges.last().is_some_and(|e| start + e > clip.right() + 1.0) {
                let limit = clip.right() - CHEVRON_W;
                let cut = last_edges.iter().map(|e| start + e).filter(|x| *x <= limit).fold(f32::NEG_INFINITY, f32::max);
                if cut > clip.left() {
                    ui.set_clip_rect(clip.with_max_x(cut + 2.0));
                }
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let mut edge = |r: &egui::Response| edges.push(r.rect.right() - start);
                let all = matches!(self.filter, Filter::All);
                let c = browser::chip(ui, &pal, tr("All"), all, None);
                edge(&c);
                reveal(&c, all);
                if c.clicked() {
                    set = Some(Filter::All);
                }
                let unsorted = self.data.pdfs.iter().any(|p| p.topic_ids.is_empty());
                if unsorted {
                    let on = matches!(self.filter, Filter::Unsorted);
                    let c = browser::chip(ui, &pal, tr("Unsorted"), on, None);
                    edge(&c);
                    reveal(&c, on);
                    if c.clicked() {
                        set = Some(Filter::Unsorted);
                    }
                }
                // Top-level topics, and the subtopics of the one open (and of
                // the topics it sits in), each after its parent.
                let mut open_path: HashSet<String> = HashSet::new();
                if let Filter::Topic(id) = &self.filter {
                    let mut cur = Some(id.clone());
                    while let Some(c) = cur {
                        if !open_path.insert(c.clone()) {
                            break;
                        }
                        cur = self.data.topic(&c).and_then(|t| t.parent.clone());
                    }
                }
                // Cross references show with the topic they are shown in.
                let mut shown: HashSet<String> = HashSet::new();
                for row in self.data.topic_tree_links(false) {
                    let Some(t) = self.data.topic(&row.id) else { continue };
                    let home = match &row.link_in {
                        Some(host) => Some(host),
                        None => t.parent.as_ref(),
                    };
                    if home.is_some_and(|p| !open_path.contains(p)) || !shown.insert(t.id.clone()) {
                        continue;
                    }
                    let active = matches!(&self.filter, Filter::Topic(id) if id == &t.id);
                    let chip = browser::chip(ui, &pal, &t.name, active, Some(parse_hex(&t.color)));
                    edge(&chip);
                    reveal(&chip, active);
                    // Hold a topic for its actions.
                    if chip.long_touched() || chip.secondary_clicked() {
                        rename = Some(t.id.clone());
                    } else if chip.clicked() {
                        // Tapping the open topic goes back up a level.
                        set = Some(if active { t.parent.clone().map_or(Filter::All, Filter::Topic) } else { Filter::Topic(t.id.clone()) });
                    }
                }
                for t in &self.data.tags {
                    let active = matches!(&self.filter, Filter::Tag(id) if id == &t.id);
                    let chip = browser::chip(ui, &pal, &format!("#{}", t.name), active, Some(parse_hex(&t.color)));
                    edge(&chip);
                    reveal(&chip, active);
                    if chip.clicked() {
                        set = Some(if active { Filter::All } else { Filter::Tag(t.id.clone()) });
                    }
                }
            });
        });
        // More chips past the right edge: a chevron there says the strip
        // slides (it was cut off mid-word with nothing to show for it).
        // (The scroll area's rect runs down the whole panel; the strip is
        // only as tall as its chips.)
        ui.ctx().data_mut(|d| d.insert_temp(edges_id, edges));
        let view = Rect::from_min_size(out.inner_rect.min, Vec2::new(out.inner_rect.width(), out.content_size.y)).intersect(ui.clip_rect());
        if out.state.offset.x + view.width() < out.content_size.x - 1.0 {
            // Past the strip's own edge too: egui lets its content show a few
            // points beyond it (room for focus outlines).
            let edge = Rect::from_min_max(Pos2::new(view.right() - CHEVRON_W, view.top()), view.right_bottom() + Vec2::new(ui.visuals().clip_rect_margin + 1.0, 0.0));
            let p = ui.painter().with_clip_rect(edge.intersect(ui.clip_rect()));
            p.rect_filled(edge, CornerRadius::ZERO, ui.visuals().panel_fill);
            icon::draw(&p, Icon::ChevronRight, Rect::from_center_size(edge.center() - Vec2::new(0.0, 1.0), Vec2::splat(18.0)), pal.txt_dim);
        }
        if let Some(f) = set {
            self.filter = f;
        }
        if let Some(id) = rename {
            self.m_menu = Some(MMenu::Topic(id));
        }
    }

    /// One document as a list row: its cover small, its name, size, topics
    /// and how far it has been read, and its ⋮. A tap opens it; holding it
    /// (or the ⋮) gives its actions.
    fn ui_list_row(&mut self, ui: &mut egui::Ui, pdf: &PdfEntry) {
        let pal = self.pal;
        const H: f32 = 76.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), H), Sense::click());
        let clip = ui.clip_rect();
        if !clip.expand2(Vec2::new(0.0, clip.height() * 0.5)).intersects(rect) {
            return;
        }
        let p = ui.painter().clone();
        if resp.is_pointer_button_down_on() {
            p.rect_filled(rect, CornerRadius::same(10), pal.card_hov.gamma_multiply(0.7));
        }
        // The cover, as on a card but small.
        let thumb = Rect::from_min_size(rect.left_top() + Vec2::new(4.0, 8.0), Vec2::new((H - 16.0) * 0.707, H - 16.0));
        p.rect_filled(thumb, CornerRadius::same(5), pal.card);
        self.ensure_cover(pdf);
        match self.covers.get(&pdf.id) {
            Some(super::Cover::Ready(tex)) => super::paint_cover(&p, tex, thumb, 0.0, CornerRadius::same(5), &pal),
            _ => icon::draw(&p, Icon::File, Rect::from_center_size(thumb.center(), Vec2::splat(20.0)), pal.txt_dim.gamma_multiply(0.5)),
        }
        p.rect_stroke(thumb, CornerRadius::same(5), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
        let progress = self.data.positions.get(&pdf.id).filter(|r| r.pages > 0 && r.page > 1).map(|r| r.progress());
        if let Some(f) = progress {
            let bar = Rect::from_min_size(Pos2::new(thumb.left() + 1.0, thumb.bottom() - 3.0), Vec2::new(thumb.width() - 2.0, 2.5));
            p.rect_filled(bar, CornerRadius::ZERO, Color32::from_black_alpha(80));
            p.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * f, 2.5)), CornerRadius::ZERO, pal.accent);
        }
        // The ⋮, finger-sized, at the right.
        let dots = Rect::from_center_size(Pos2::new(rect.right() - 22.0, rect.center().y), Vec2::splat(44.0));
        let dots_resp = ui.interact(dots, egui::Id::new(("m-row-dots", pdf.id.as_str())), Sense::click());
        icon::draw(&p, Icon::DotsV, Rect::from_center_size(dots.center(), Vec2::splat(20.0)), pal.txt_dim);
        // Name and what it holds, between the two.
        let x = thumb.right() + 14.0;
        let text_w = (dots.left() - 4.0 - x).max(20.0);
        let name_font = egui::FontId::proportional(15.0);
        let name = fit_text(&p, &self.shown_name(pdf), &name_font, text_w);
        p.text(Pos2::new(x, rect.center().y - 11.0), egui::Align2::LEFT_CENTER, &name, name_font, if pdf.exists { pal.txt } else { pal.txt_dim });
        // The topic open goes without saying.
        let open_topic = if let Filter::Topic(id) = &self.filter { Some(id.as_str()) } else { None };
        let topics: Vec<&str> = pdf.topic_ids.iter().filter(|id| open_topic != Some(id.as_str())).filter_map(|id| self.data.topic(id)).map(|t| t.name.as_str()).collect();
        let mut meta = vec![super::fmt_size(pdf.size)];
        match topics.len() {
            0 => {}
            1 => meta.push(topics[0].to_string()),
            n => meta.push(trf!("{n} topics", n = n)),
        }
        if let Some(f) = progress {
            meta.push(format!("{}%", (f * 100.0).round() as u32));
        }
        if !pdf.exists {
            meta.insert(0, tr("missing").to_string());
        }
        let meta_font = egui::FontId::proportional(12.5);
        let meta = fit_text(&p, &meta.join(" · "), &meta_font, text_w);
        p.text(Pos2::new(x, rect.center().y + 12.0), egui::Align2::LEFT_CENTER, meta, meta_font, if pdf.exists { pal.txt_dim } else { Color32::from_rgb(0xe0, 0x5d, 0x5d) });
        // A hairline between rows, under the text only.
        p.hline(x..=rect.right(), rect.bottom() - 0.5, Stroke::new(1.0_f32, pal.border.gamma_multiply(0.6)));
        if dots_resp.clicked() || resp.long_touched() || resp.secondary_clicked() {
            self.m_menu = Some(MMenu::Card(pdf.id.clone()));
        } else if resp.clicked() && !dots_resp.hovered() {
            self.selected.clear();
            self.open_reader(pdf);
        }
    }

    /// A topic's actions, from holding its chip: rename, a new subtopic,
    /// moving it into another topic, and deleting it.
    fn ui_mobile_topic_menu(&mut self, ctx: &egui::Context, id: &str) {
        let pal = self.pal;
        let Some(t) = self.data.topic(id).cloned() else {
            self.m_menu = None;
            return;
        };
        let inside = self.data.topic_home_subtree(id);
        let tree = self.data.topic_tree(false);
        let (mut rename, mut sub, mut delete) = (false, false, false);
        let mut move_to: Option<Option<String>> = None;
        let mut also: Option<(String, bool)> = None;
        let dismiss = bottom_sheet(ctx, &pal, "m-topic-menu", |ui| {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(self.data.topic_path(id)).color(pal.txt).size(16.0).strong()).wrap());
            });
            ui.add_space(6.0);
            rename = sheet_row(ui, &pal, Icon::Rename, pal.txt, tr("Rename"), true).clicked();
            sub = sheet_row(ui, &pal, Icon::Plus, pal.accent, tr("New subtopic…"), true).clicked();
            sheet_section(ui, &pal, tr("Move into"));
            if sheet_row(ui, &pal, Icon::Library, pal.txt_dim, tr("Top level"), t.parent.is_some()).clicked() {
                move_to = Some(None);
            }
            for row in &tree {
                if inside.contains(&row.id) {
                    continue;
                }
                let Some(d) = self.data.topic(&row.id) else { continue };
                let here = t.parent.as_deref() == Some(row.id.as_str());
                if sheet_row_ex(ui, &pal, Icon::Folder, parse_hex(&d.color), &d.name, !here, None, row.depth).clicked() {
                    move_to = Some(Some(row.id.clone()));
                }
            }
            // The same topic inside other topics too, without a copy.
            let others: Vec<_> = tree.iter().filter(|r| !inside.contains(&r.id) && t.parent.as_deref() != Some(r.id.as_str())).collect();
            if !others.is_empty() {
                sheet_section(ui, &pal, tr("Also show in"));
                for row in others {
                    let Some(d) = self.data.topic(&row.id) else { continue };
                    let on = t.also.contains(&d.id);
                    if sheet_toggle_in(ui, &pal, Icon::Folder, parse_hex(&d.color), &d.name, on, row.depth).clicked() {
                        also = Some((d.id.clone(), !on));
                    }
                }
            }
            ui.add_space(6.0);
            ui.separator();
            delete = sheet_row(ui, &pal, Icon::Trash, DANGER, tr("Delete topic"), true).clicked();
        });
        if rename {
            self.m_menu = None;
            self.start_topic_rename(id);
        } else if sub {
            self.m_menu = None;
            self.start_new_topic(Some(id.to_string()));
        } else if delete {
            self.m_menu = None;
            self.confirm_delete_topic = Some(id.to_string());
        } else if let Some(dest) = move_to {
            self.m_menu = None;
            self.move_topic(id, dest);
        } else if let Some((other, on)) = also {
            // Stays open, so several can be ticked.
            self.set_also(ctx, id, &other, on);
        } else if dismiss {
            self.m_menu = None;
        }
    }

    /// "Continue reading" as a sideways strip of cards.
    fn ui_mobile_continue(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        let mut recent: Vec<(PdfEntry, ReadPos)> = self
            .data
            .pdfs
            .iter()
            .filter(|p| p.exists)
            .filter_map(|p| self.data.positions.get(&p.id).filter(|r| r.opened > 0 && r.pages > 0).map(|r| (p.clone(), *r)))
            .collect();
        if recent.is_empty() {
            return;
        }
        recent.sort_by(|a, b| b.1.opened.cmp(&a.1.opened));
        let total = recent.len();
        recent.truncate(RECENT_SHOWN);
        // One row 44 tall, both ends centred in it.
        let row_w = ui.available_width();
        ui.allocate_ui_with_layout(Vec2::new(row_w, 44.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(tr("Continue reading")).color(pal.txt).size(15.0).strong());
            if total > RECENT_SHOWN {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(110.0, 44.0), Sense::click());
                    ui.painter().text(r.right_center() - Vec2::new(16.0, 0.0), egui::Align2::RIGHT_CENTER, trf!("See all ({n})", n = total), egui::FontId::proportional(14.0), pal.accent);
                    if resp.clicked() {
                        self.filter = Filter::Reading;
                    }
                });
            }
        });
        ui.add_space(8.0);
        let card_w = (ui.available_width() * 0.82).min(300.0);
        let mut open = None;
        let mut forget: Option<String> = None;
        egui::ScrollArea::horizontal().id_salt("m-recent").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (pdf, pos) in &recent {
                    self.ensure_cover(pdf);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, 96.0), Sense::click());
                    // A finger-sized × in the corner takes it out of the strip.
                    let x_rect = Rect::from_min_size(Pos2::new(rect.right() - 44.0, rect.top()), Vec2::splat(44.0));
                    let x_resp = ui.interact(x_rect, egui::Id::new(("m-recent-x", &pdf.id)), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(rect, CornerRadius::same(12), if resp.is_pointer_button_down_on() { pal.card_hov } else { pal.card });
                    p.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                    let cover = Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(54.0, 76.0));
                    if let Some(Cover::Ready(tex)) = self.covers.get(&pdf.id) {
                        paint_cover(p, tex, cover, 4.0, CornerRadius::same(3), &pal);
                    } else {
                        p.rect_filled(cover, CornerRadius::same(3), Color32::WHITE);
                        icon::draw(p, Icon::File, cover.shrink(13.0), pal.txt_dim);
                    }
                    let x = cover.right() + 12.0;
                    let w = rect.right() - x - 12.0;
                    let font = egui::FontId::proportional(14.0);
                    p.text(Pos2::new(x, rect.top() + 14.0), egui::Align2::LEFT_TOP, fit_text(p, &self.shown_name(pdf), &font, w - 28.0), font, pal.txt);
                    if x_resp.is_pointer_button_down_on() {
                        p.circle_filled(x_rect.center(), 15.0, pal.card_hov);
                    }
                    icon::draw(p, Icon::Close, Rect::from_center_size(x_rect.center(), Vec2::splat(15.0)), pal.txt_dim);
                    let pct = (pos.progress() * 100.0).round() as i32;
                    p.text(Pos2::new(x, rect.top() + 38.0), egui::Align2::LEFT_TOP, trf!("Page {page} of {pages} · {pct}%", page = pos.page, pages = pos.pages, pct = pct), egui::FontId::proportional(12.0), pal.txt_dim);
                    let track = Rect::from_min_size(Pos2::new(x, rect.bottom() - 22.0), Vec2::new(w, 4.0));
                    p.rect_filled(track, CornerRadius::same(2), pal.border);
                    p.rect_filled(Rect::from_min_size(track.min, Vec2::new(w * pos.progress().max(0.02), 4.0)), CornerRadius::same(2), pal.accent);
                    if x_resp.clicked() {
                        forget = Some(pdf.id.clone());
                    } else if resp.clicked() {
                        open = Some(pdf.clone());
                    }
                }
            });
        });
        ui.add_space(20.0);
        if let Some(id) = forget {
            self.forget_recent(ui.ctx(), &id);
        } else if let Some(pdf) = open {
            self.open_reader(&pdf);
        }
    }

    // ── Reader ──────────────────────────────────────────────────────────────

    /// The reader's touch bars (top and bottom). Returns what was asked for.
    pub(super) fn ui_mobile_reader_bars(&mut self, ctx: &egui::Context) -> ReaderActions {
        let pal = self.pal;
        let mut a = ReaderActions::default();
        // Reading with the bars hidden (tap the page): they slide away.
        let shown = !self.m_immersive;
        let unsaved = self.reader_unsaved();
        let cur_tone = self.tone;
        let mut toggle_sheet = false;
        let mut open_menu = false;
        // The ⋮ sheet first, so it takes Back before the reader does.
        if self.m_menu == Some(MMenu::Reader) {
            self.ui_mobile_reader_menu(ctx, &mut a, unsaved, cur_tone);
        }
        let Some(r) = &mut self.reader else { return a };

        egui::TopBottomPanel::top("m-reader-top")
            .exact_height(TOP_H)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(4, 0)))
            .show_animated(ctx, shown, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if touch_icon(ui, &pal, Icon::Back, pal.txt, false).clicked() {
                        a.close = true;
                    }
                    let right_w = 44.0 * 2.0 + 70.0;
                    let font = egui::FontId::proportional(15.0);
                    let name = fit_text(ui.painter(), &r.name, &font, (ui.available_width() - right_w).max(40.0));
                    ui.label(egui::RichText::new(name).color(pal.txt).size(15.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let more = touch_icon(ui, &pal, Icon::DotsV, pal.txt, false);
                        if more.clicked() {
                            open_menu = true;
                        }
                        if unsaved {
                            let c = more.rect.right_top() + Vec2::new(-12.0, 12.0);
                            ui.painter().circle_filled(c, 4.0, pal.accent);
                        }
                        let total = if r.page_count == 0 { "…".to_string() } else { r.page_count.to_string() };
                        ui.label(egui::RichText::new(format!("{} / {}", r.current_page, total)).color(pal.txt_dim).size(13.0));
                    });
                });
            });

        // Highlight colours / copy, just above the tool bar when relevant.
        let has_sel = r.selection.as_ref().is_some_and(|s| !s.text.is_empty());
        let signing = r.sign.is_some();
        let colors = matches!(r.tool, ReaderTool::Highlight | ReaderTool::Note | ReaderTool::Text);
        // (Text selected with the other tools has its own bar, on the page.)
        if !signing && colors {
            egui::TopBottomPanel::bottom("m-reader-sub")
                .exact_height(48.0)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(16, 0)))
                .show_separator_line(false)
                .show_animated(ctx, shown, |ui| {
                    ui.horizontal_centered(|ui| {
                        if r.tool == ReaderTool::Text {
                            // Ink and size for text boxes.
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for c in super::TEXT_COLORS {
                                if super::color_dot(ui, &pal, c, 40.0, r.text_color == c).clicked() {
                                    r.text_color = c.to_string();
                                }
                            }
                            ui.add_space(8.0);
                            for (sz, _) in super::TEXT_SIZES {
                                if super::size_chip(ui, &pal, *sz, 40.0, r.text_size == *sz).clicked() {
                                    r.text_size = *sz;
                                }
                            }
                        } else if colors {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for c in HL_COLORS {
                                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
                                ui.painter().circle_filled(rect.center(), 12.0, parse_hex(c));
                                if &r.hl_color == c {
                                    ui.painter().circle_stroke(rect.center(), 15.5, Stroke::new(2.0_f32, pal.txt));
                                }
                                if resp.clicked() {
                                    r.hl_color = c.to_string();
                                }
                            }
                        }
                        if has_sel {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let btn = egui::Button::image_and_text(
                                    egui::Image::new(egui::ImageSource::Uri("bytes://folio-icon/copy.svg".into())).tint(pal.txt).fit_to_exact_size(Vec2::splat(16.0)),
                                    egui::RichText::new(tr("Copy")).size(14.0),
                                )
                                .min_size(Vec2::new(90.0, 36.0))
                                .corner_radius(CornerRadius::same(18));
                                if ui.add(btn).clicked() {
                                    a.copy = true;
                                }
                            });
                        }
                    });
                });
        }

        egui::TopBottomPanel::bottom("m-reader-bottom")
            .exact_height(BOTTOM_H)
            .frame(egui::Frame::new().fill(pal.panel))
            .show_animated(ctx, shown && !signing, |ui| {
                let w = ui.available_width();
                let items: [(Icon, bool); 7] = [
                    (Icon::Contents, self.show_outline),
                    (Icon::Hand, r.tool == ReaderTool::Pan),
                    (Icon::Cursor, r.tool == ReaderTool::Select),
                    (Icon::Marker, r.tool == ReaderTool::Highlight),
                    (Icon::Note, r.tool == ReaderTool::Note),
                    (Icon::Text, r.tool == ReaderTool::Text),
                    (Icon::Search, r.find.open),
                ];
                let cell = w / items.len() as f32;
                let top = ui.max_rect().top();
                for (i, (ic, active)) in items.into_iter().enumerate() {
                    let rect = Rect::from_center_size(Pos2::new(ui.max_rect().left() + cell * (i as f32 + 0.5), top + BOTTOM_H / 2.0), Vec2::new(cell.min(64.0), 46.0));
                    let resp = ui.interact(rect, egui::Id::new(("m-tool", i)), Sense::click());
                    if active {
                        ui.painter().rect_filled(rect.shrink2(Vec2::new(6.0, 4.0)), CornerRadius::same(14), pal.accent.gamma_multiply(0.22));
                    } else if resp.is_pointer_button_down_on() {
                        ui.painter().rect_filled(rect.shrink2(Vec2::new(6.0, 4.0)), CornerRadius::same(14), pal.card_hov);
                    }
                    icon::draw(ui.painter(), ic, Rect::from_center_size(rect.center(), Vec2::splat(24.0)), if active { pal.accent } else { pal.txt });
                    if resp.clicked() {
                        match i {
                            0 => toggle_sheet = true,
                            1 => r.tool = ReaderTool::Pan,
                            2 => r.tool = ReaderTool::Select,
                            3 => r.tool = if r.tool == ReaderTool::Highlight { ReaderTool::Pan } else { ReaderTool::Highlight },
                            4 => r.tool = if r.tool == ReaderTool::Note { ReaderTool::Pan } else { ReaderTool::Note },
                            5 => r.tool = if r.tool == ReaderTool::Text { ReaderTool::Pan } else { ReaderTool::Text },
                            _ => {
                                if r.find.open {
                                    close_find(&self.worker, r);
                                } else {
                                    a.find = true;
                                }
                            }
                        }
                    }
                }
            });

        if toggle_sheet {
            self.show_outline = !self.show_outline;
        }
        if open_menu {
            self.m_menu = Some(MMenu::Reader);
        }
        a
    }

    /// The contents / pages / highlights panel as a sheet over the page.
    pub(super) fn ui_mobile_sheet(&mut self, ctx: &egui::Context) {
        if !self.show_outline {
            return;
        }
        let pal = self.pal;
        let back = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if backdrop(ctx, "m-sheet-backdrop") || back {
            self.show_outline = false;
            return;
        }
        let screen = self.safe_rect(ctx);
        let w = (screen.width() * 0.86).min(380.0);
        let rect = Rect::from_min_size(screen.min, Vec2::new(w, screen.height()));
        let jumped_before = self.reader.as_ref().is_some_and(|r| r.scroll_to.is_some());
        egui::Area::new(egui::Id::new("m-sheet"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.panel)
                    .inner_margin(egui::Margin { left: 14, right: 14, top: 16, bottom: 10 })
                    .shadow(egui::Shadow { offset: [6, 0], blur: 24, spread: 0, color: Color32::from_black_alpha(90) })
                    .show(ui, |ui| {
                        let inner = rect.size() - Vec2::new(28.0, 26.0);
                        ui.set_min_size(inner);
                        ui.set_max_size(inner);
                        self.ui_outline(ui);
                    });
            });
        // Picking an entry (contents, page or highlight) closes the sheet.
        let jumped = self.reader.as_ref().is_some_and(|r| r.scroll_to.is_some());
        if jumped && !jumped_before {
            self.show_outline = false;
        }
    }
}

// ── Sheets ─────────────────────────────────────────────────────────────────

/// Which ⋮ sheet is open on a phone.
#[derive(Clone, PartialEq)]
pub(super) enum MMenu {
    Library,
    Reader,
    /// A document card's actions (its id).
    Card(String),
    /// A topic's actions (its id): rename, subtopic, move, delete.
    Topic(String),
}

pub(super) enum LibAction {
    Open,
    Add,
    Export,
    Import,
    Organize,
    Graph,
    Lab,
    Settings,
    #[cfg_attr(not(feature = "drive"), allow(dead_code))]
    Drive,
}

/// Space taken at the bottom of the screen: the navigation bar, or the
/// on-screen keyboard while it is up (the window doesn't shrink for it).
/// The floating "add" button's size.
const FAB: f32 = 58.0;
/// The width kept at the end of the topic strip for its chevron.
const CHEVRON_W: f32 = 28.0;

pub(super) fn bottom_inset(ctx: &egui::Context) -> f32 {
    let (_, nav) = platform::system_bar_px();
    let now = nav.max(platform::keyboard_px()) / ctx.pixels_per_point();
    // Hold still while a finger is on the screen (and on the frame it lifts).
    // Touching a button takes the focus from a text box, which drops the
    // keyboard at once; if a sheet sitting on the keyboard dropped with it,
    // the button would slide out from under the finger and the tap would miss.
    let key = egui::Id::new("bottom-inset");
    let held = ctx.input(|i| i.pointer.any_down() || i.pointer.any_released());
    match ctx.data(|d| d.get_temp::<f32>(key)) {
        Some(last) if held => last,
        _ => {
            ctx.data_mut(|d| d.insert_temp(key, now));
            now
        }
    }
}

/// A panel rising from the bottom edge, full width, with a grab handle.
/// Sits on top of the keyboard when it is up. Used for menus and dialogs.
pub(super) fn sheet_frame<R>(ctx: &egui::Context, pal: &Pal, id: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let screen = ctx.screen_rect();
    let w = screen.width().min(560.0);
    // Slide up from below the screen edge as it opens.
    let t = appear(ctx, id, 0.22);
    let h = ctx.memory(|m| m.area_rect(egui::Id::new(id))).map_or(360.0, |r| r.height());
    // Reach down behind the navigation bar (so the dimmed backdrop leaves no
    // seam under the sheet), but sit on top of the keyboard when it is up.
    let nav = platform::system_bar_px().1 / ctx.pixels_per_point();
    // The keyboard's height is measured from the screen's bottom edge.
    let inset = bottom_inset(ctx);
    let lift = if inset > nav + 0.5 { inset } else { 0.0 };
    let under = if lift > 0.0 { 0.0 } else { nav };
    egui::Area::new(egui::Id::new(id))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -lift + (1.0 - t) * (h + 20.0)])
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(pal.panel)
                .corner_radius(CornerRadius { nw: 20, ne: 20, sw: 0, se: 0 })
                .inner_margin(egui::Margin { left: 16, right: 16, top: 8, bottom: 14 + under.round() as i8 })
                .shadow(egui::Shadow { offset: [0, -2], blur: 24, spread: 0, color: Color32::from_black_alpha(90) })
                .show(ui, |ui| {
                    ui.set_width(w - 32.0);
                    // An area's content is limited to last frame's size, which
                    // would keep the sheet from ever growing: give it its full
                    // room first (this resets the cursor, so before the handle).
                    ui.set_max_height(screen.height() * 0.9);
                    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
                    let handle = Rect::from_center_size(Pos2::new(r.center().x, r.top() + 5.0), Vec2::new(36.0, 4.0));
                    ui.painter().rect_filled(handle, CornerRadius::same(2), pal.txt_dim.gamma_multiply(0.4));
                    add(ui)
                })
                .inner
        })
        .inner
}

/// A menu sheet over a dimmed screen. Returns true when it should close
/// (a tap outside it, or Back).
fn bottom_sheet(ctx: &egui::Context, pal: &Pal, id: &str, add: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut dismiss = backdrop(ctx, &format!("{id}-backdrop"));
    dismiss |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let max_h = ctx.screen_rect().height() * 0.75;
    sheet_frame(ctx, pal, id, |ui| {
        egui::ScrollArea::vertical().id_salt((id, "scroll")).max_height(max_h).auto_shrink([false, true]).show(ui, add);
    });
    dismiss
}

/// A full-width menu row: icon and label, 52 pt tall.
pub(super) fn sheet_row(ui: &mut egui::Ui, pal: &Pal, ic: Icon, tint: Color32, label: &str, enabled: bool) -> egui::Response {
    sheet_row_ex(ui, pal, ic, tint, label, enabled, None, 0)
}

/// A row that switches something on and off (a tick on the right).
fn sheet_toggle(ui: &mut egui::Ui, pal: &Pal, ic: Icon, tint: Color32, label: &str, on: bool) -> egui::Response {
    sheet_row_ex(ui, pal, ic, tint, label, true, Some(on), 0)
}

/// `sheet_toggle`, stepped in `depth` levels (a subtopic under its topic).
fn sheet_toggle_in(ui: &mut egui::Ui, pal: &Pal, ic: Icon, tint: Color32, label: &str, on: bool, depth: usize) -> egui::Response {
    sheet_row_ex(ui, pal, ic, tint, label, true, Some(on), depth)
}

fn sheet_row_ex(ui: &mut egui::Ui, pal: &Pal, ic: Icon, tint: Color32, label: &str, enabled: bool, on: Option<bool>, depth: usize) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), sense);
    let p = ui.painter();
    if enabled && resp.is_pointer_button_down_on() {
        p.rect_filled(rect, CornerRadius::same(10), pal.card_hov);
    }
    let alpha = if enabled { 1.0 } else { 0.35 };
    let left = rect.left() + depth.min(4) as f32 * 18.0;
    icon::draw(p, ic, Rect::from_center_size(Pos2::new(left + 22.0, rect.center().y), Vec2::splat(22.0)), tint.gamma_multiply(alpha));
    let right = if on.is_some() { 44.0 } else { 8.0 };
    let font = egui::FontId::proportional(16.0);
    let text = fit_text(p, label, &font, (rect.right() - left - 52.0 - right).max(20.0));
    p.text(Pos2::new(left + 52.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font, pal.txt.gamma_multiply(alpha));
    if let Some(on) = on {
        let c = Pos2::new(rect.right() - 22.0, rect.center().y);
        if on {
            icon::draw(p, Icon::Success, Rect::from_center_size(c, Vec2::splat(24.0)), pal.accent);
        } else {
            p.circle_stroke(c, 10.0, Stroke::new(1.5_f32, pal.txt_dim.gamma_multiply(0.6)));
        }
    }
    resp
}

/// The Google Drive row: Drive's own mark, in colour once signed in.
#[cfg(feature = "drive")]
fn drive_row(ui: &mut egui::Ui, pal: &Pal, connected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::click());
    let p = ui.painter();
    if resp.is_pointer_button_down_on() {
        p.rect_filled(rect, CornerRadius::same(10), pal.card_hov);
    }
    icon::draw_drive(p, Rect::from_center_size(Pos2::new(rect.left() + 22.0, rect.center().y), Vec2::splat(20.0)), connected);
    p.text(Pos2::new(rect.left() + 52.0, rect.center().y), egui::Align2::LEFT_CENTER, "Google Drive", egui::FontId::proportional(16.0), pal.txt);
    resp
}

/// A small heading between groups of rows.
fn sheet_section(ui: &mut egui::Ui, pal: &Pal, label: &str) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(egui::RichText::new(label).color(pal.txt_dim).size(12.5).strong());
    });
    ui.add_space(2.0);
}

/// A square button with an icon over a short label (a row of these at the
/// top of the reader's sheet).
fn sheet_tile(ui: &mut egui::Ui, pal: &Pal, ic: Icon, label: &str, w: f32, enabled: bool, active: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 68.0), sense);
    let p = ui.painter();
    let bg = if active {
        pal.accent.gamma_multiply(0.18)
    } else if enabled && resp.is_pointer_button_down_on() {
        pal.card_hov
    } else {
        pal.card
    };
    p.rect_filled(rect.shrink(2.0), CornerRadius::same(12), bg);
    let tint = if active { pal.accent } else { pal.txt }.gamma_multiply(if enabled { 1.0 } else { 0.35 });
    icon::draw(p, ic, Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 25.0), Vec2::splat(22.0)), tint);
    let font = egui::FontId::proportional(12.0);
    let text = fit_text(p, label, &font, w - 10.0);
    p.text(Pos2::new(rect.center().x, rect.bottom() - 15.0), egui::Align2::CENTER_CENTER, text, font, pal.txt_dim.gamma_multiply(if enabled { 1.0 } else { 0.5 }));
    resp
}

/// A sheet tile showing "Aa", small or big, for the EPUB type size.
fn sheet_tile_aa(ui: &mut egui::Ui, pal: &Pal, big: bool, label: &str, w: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 68.0), Sense::click());
    let p = ui.painter();
    let bg = if resp.is_pointer_button_down_on() { pal.card_hov } else { pal.card };
    p.rect_filled(rect.shrink(2.0), CornerRadius::same(12), bg);
    super::paint_aa(p, Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 25.0), Vec2::splat(30.0)), big, pal.txt);
    let font = egui::FontId::proportional(12.0);
    let text = fit_text(p, label, &font, w - 10.0);
    p.text(Pos2::new(rect.center().x, rect.bottom() - 15.0), egui::Align2::CENTER_CENTER, text, font, pal.txt_dim);
    resp
}

impl Folio {
    /// Any dialog or sheet that should get Back before the screen behind it.
    pub(super) fn modal_open(&self) -> bool {
        #[cfg(feature = "drive")]
        if self.drive.browsing {
            return true;
        }
        self.settings_open || self.palette.is_some() || self.show_shortcuts || self.intro.is_some() || self.organize.is_some() || self.update_dialog_open() || self.sign_pad.is_some() || self.signed_done.is_some() || self.m_menu.is_some() || self.card_menu.is_some() || self.confirm.is_some() || self.note_edit.is_some() || self.show_new_topic || self.show_new_tag || self.renaming.is_some() || self.renaming_topic.is_some() || self.confirm_delete_topic.is_some()
    }

    /// Library ⋮: open, add, export, import, Drive and settings.
    fn ui_mobile_lib_menu(&mut self, ctx: &egui::Context) -> (bool, Option<LibAction>) {
        let pal = self.pal;
        let mut act = None;
        let layout = self.data.m_layout;
        let mut pick = None;
        let dismiss = bottom_sheet(ctx, &pal, "m-lib-menu", |ui| {
            // How the documents are shown.
            let w = ((ui.available_width() - 2.0 * 8.0) / 3.0).floor();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (k, ic, label) in [(0, Icon::Grid2, tr("Grid")), (1, Icon::Grid3, tr("Compact")), (2, Icon::List, tr("List"))] {
                    if sheet_tile(ui, &pal, ic, label, w, true, layout == k).clicked() {
                        pick = Some(k);
                    }
                }
            });
            ui.add_space(6.0);
            if sheet_row(ui, &pal, Icon::Open, pal.txt, tr("Open a document"), true).clicked() {
                act = Some(LibAction::Open);
            }
            if sheet_row(ui, &pal, Icon::Plus, pal.txt, tr("Add documents"), true).clicked() {
                act = Some(LibAction::Add);
            }
            if sheet_row(ui, &pal, Icon::Organize, pal.txt, tr("Organize by topic…"), true).clicked() {
                act = Some(LibAction::Organize);
            }
            if sheet_row(ui, &pal, Icon::Graph, pal.txt, tr("Topic graph"), true).clicked() {
                act = Some(LibAction::Graph);
            }
            if sheet_row(ui, &pal, Icon::Lab, pal.txt, tr("PDF Lab"), true).clicked() {
                act = Some(LibAction::Lab);
            }
            if sheet_row(ui, &pal, Icon::Export, pal.txt, tr("Export library"), true).clicked() {
                act = Some(LibAction::Export);
            }
            if sheet_row(ui, &pal, Icon::Import, pal.txt, tr("Import library"), true).clicked() {
                act = Some(LibAction::Import);
            }
            #[cfg(feature = "drive")]
            if drive_row(ui, &pal, matches!(self.drive.status, crate::drive::Status::Connected(_))).clicked() {
                act = Some(LibAction::Drive);
            }
            if sheet_row(ui, &pal, Icon::Settings, pal.txt, tr("Settings"), true).clicked() {
                act = Some(LibAction::Settings);
            }
            ui.add_space(6.0);
        });
        if let Some(k) = pick.filter(|k| *k != self.data.m_layout) {
            self.data.m_layout = k;
            self.save();
        }
        (dismiss, act)
    }

    /// A document's actions: open, rename, topics, tags, remove.
    fn ui_mobile_card_menu(&mut self, ctx: &egui::Context, id: &str) {
        let pal = self.pal;
        let Some(pdf) = self.data.pdfs.iter().find(|p| p.id == id).cloned() else {
            self.m_menu = None;
            return;
        };
        let topics = self.data.topics.clone();
        let tags = self.data.tags.clone();
        let mut close = false;
        let (mut open, mut rename, mut remove, mut new_topic, mut new_tag, mut share) = (false, false, false, false, false, false);
        let recent = self.last_read(id) > 0;
        let mut forget = false;
        let mut refresh = false;
        let mut flip_topic: Option<String> = None;
        let mut flip_tag: Option<String> = None;
        let dismiss = bottom_sheet(ctx, &pal, "m-card-menu", |ui| {
            // The document's name, in full (it may be long).
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                ui.add(egui::Label::new(egui::RichText::new(self.shown_name(&pdf)).color(pal.txt).size(16.0).strong()).wrap());
            });
            ui.add_space(6.0);
            open = sheet_row(ui, &pal, Icon::File, pal.txt, tr("Open"), true).clicked();
            rename = sheet_row(ui, &pal, Icon::Rename, pal.txt, tr("Rename"), true).clicked();
            share = sheet_row(ui, &pal, Icon::Share, pal.txt, tr("Share"), true).clicked();
            refresh = sheet_row(ui, &pal, Icon::Refresh, pal.txt, tr("Refresh"), true).clicked();
            if recent {
                forget = sheet_row(ui, &pal, Icon::Recent, pal.txt, tr("Remove from Continue reading"), true).clicked();
            }
            sheet_section(ui, &pal, tr("Topics"));
            for row in self.data.topic_tree(false) {
                let Some(t) = topics.iter().find(|t| t.id == row.id) else { continue };
                if sheet_toggle_in(ui, &pal, Icon::Folder, parse_hex(&t.color), &t.name, pdf.in_topic(&t.id), row.depth).clicked() {
                    flip_topic = Some(t.id.clone());
                }
            }
            new_topic = sheet_row(ui, &pal, Icon::Plus, pal.accent, tr("New topic…"), true).clicked();
            sheet_section(ui, &pal, tr("Tags"));
            for t in &tags {
                if sheet_toggle(ui, &pal, Icon::Tag, parse_hex(&t.color), &t.name, pdf.tag_ids.contains(&t.id)).clicked() {
                    flip_tag = Some(t.id.clone());
                }
            }
            new_tag = sheet_row(ui, &pal, Icon::Plus, pal.accent, &format!("{}…", tr("New tag")), true).clicked();
            ui.add_space(6.0);
            ui.separator();
            remove = sheet_row(ui, &pal, Icon::Trash, DANGER, tr("Remove from library"), true).clicked();
        });
        if let Some(t) = flip_topic {
            if let Some(p) = self.data.pdfs.iter_mut().find(|p| p.id == id) {
                if p.in_topic(&t) { p.topic_ids.retain(|x| x != &t); } else { p.topic_ids.push(t); }
            }
            self.save();
        }
        if let Some(t) = flip_tag {
            if let Some(p) = self.data.pdfs.iter_mut().find(|p| p.id == id) {
                if p.tag_ids.contains(&t) { p.tag_ids.retain(|x| x != &t); } else { p.tag_ids.push(t); }
            }
            self.save();
        }
        if open {
            self.open_reader(&pdf);
            close = true;
        }
        if share {
            self.share_pdf(ctx, &pdf.id, &pdf.path, true);
            close = true;
        }
        if forget {
            self.forget_recent(ctx, &pdf.id);
            close = true;
        }
        if refresh {
            self.refresh_docs(ctx, std::slice::from_ref(&pdf.id));
            close = true;
        }
        if rename {
            self.start_rename(&pdf);
            close = true;
        }
        if new_topic || new_tag {
            self.edit_name.clear();
            self.edit_color = self.pal.swatch.to_string();
            if new_topic {
                self.show_new_topic = true;
                self.new_topic_parent = None;
                self.pending_topic_pdfs = vec![pdf.id.clone()];
            } else {
                self.show_new_tag = true;
                self.pending_tag_pdf = Some(pdf.id.clone());
            }
            close = true;
        }
        if remove {
            self.confirm = Some(Confirm::RemovePdfs(vec![pdf.id.clone()]));
            close = true;
        }
        if close || dismiss {
            self.m_menu = None;
        }
    }

    /// Reader ⋮: undo/redo and fit as tiles, then save, copy, rename and the
    /// page colour.
    fn ui_mobile_reader_menu(&mut self, ctx: &egui::Context, a: &mut ReaderActions, unsaved: bool, cur_tone: Tone) {
        let pal = self.pal;
        let Some(r) = self.reader.as_ref() else { return };
        let (can_undo, can_redo, fit, saving, flow) = (!r.undo.is_empty(), !r.redo.is_empty(), r.fit, r.saving, r.flow);
        // Pages turn in a PDF or DjVu, not while signing.
        let turnable = r.turnable() && r.sign.is_none();
        let writable = crate::doc::writable(&r.path);
        let in_library = self.data.pdfs.iter().find(|p| p.id == r.pdf_id).cloned();
        let book = r.book;
        // A phone is always full screen; a narrow desktop window is not.
        let full = (!platform::is_phone()).then_some(self.full);
        let mut close = false;
        let mut rename = false;
        let dismiss = bottom_sheet(ctx, &pal, "m-reader-menu", |ui| {
            let w = ((ui.available_width() - 3.0 * 8.0) / 4.0).floor();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if sheet_tile(ui, &pal, Icon::Undo, tr("Undo"), w, can_undo, false).clicked() {
                    a.undo = true;
                }
                if sheet_tile(ui, &pal, Icon::Redo, tr("Redo"), w, can_redo, false).clicked() {
                    a.redo = true;
                }
                if flow {
                    // A flowing book: its type size, where a PDF has fit.
                    if sheet_tile_aa(ui, &pal, false, tr("Smaller text"), w).clicked() {
                        a.type_step = -1;
                    }
                    if sheet_tile_aa(ui, &pal, true, tr("Bigger text"), w).clicked() {
                        a.type_step = 1;
                    }
                } else {
                    if sheet_tile(ui, &pal, Icon::FitWidth, tr("Width"), w, true, fit == Some(Fit::Width)).clicked() {
                        a.fit = Some(Fit::Width);
                    }
                    if sheet_tile(ui, &pal, Icon::FitPage, tr("Whole page"), w, true, fit == Some(Fit::Page)).clicked() {
                        a.fit = Some(Fit::Page);
                    }
                }
            });
            if turnable {
                // Two to a row: "Girar a la izquierda" needs the room.
                ui.add_space(8.0);
                let half = ((ui.available_width() - 8.0) / 2.0).floor();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if sheet_tile(ui, &pal, Icon::RotateLeft, tr("Rotate left"), half, true, false).clicked() {
                        a.rotate = -1;
                    }
                    if sheet_tile(ui, &pal, Icon::RotateRight, tr("Rotate right"), half, true, false).clicked() {
                        a.rotate = 1;
                    }
                });
            }
            ui.add_space(8.0);
            // Only a PDF can hold highlights and signatures.
            if writable {
                let save_label = if saving { tr("Saving…") } else { tr("Save into the PDF") };
                if sheet_row(ui, &pal, Icon::Save, if unsaved { pal.accent } else { pal.txt }, save_label, unsaved && !saving).clicked() {
                    a.save = true;
                    close = true;
                }
                if sheet_row(ui, &pal, Icon::SaveCopy, pal.txt, tr("Save a copy"), true).clicked() {
                    a.save_copy = true;
                    close = true;
                }
            }
            if sheet_row(ui, &pal, Icon::Share, pal.txt, tr("Share"), true).clicked() {
                a.share = true;
                close = true;
            }
            if sheet_row(ui, &pal, Icon::Refresh, pal.txt, tr("Refresh"), true).clicked() {
                a.refresh = true;
                close = true;
            }
            if writable && sheet_row(ui, &pal, Icon::Sign, pal.txt, tr("Sign…"), true).clicked() {
                a.sign = true;
                close = true;
            }
            if in_library.is_some() && sheet_row(ui, &pal, Icon::Rename, pal.txt, tr("Rename"), true).clicked() {
                rename = true;
                close = true;
            }
            if sheet_toggle(ui, &pal, Icon::Book, pal.txt, tr("Book layout"), book).clicked() {
                a.book = Some(!book);
            }
            if let Some(on) = full {
                if sheet_toggle(ui, &pal, Icon::Maximize, pal.txt, tr("Full screen"), on).clicked() {
                    a.full = Some(!on);
                    close = true;
                }
            }
            sheet_section(ui, &pal, tr("Page colour"));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (t, fill, label) in [
                    (Tone::Normal, Color32::WHITE, tr("Normal")),
                    (Tone::Sepia, Color32::from_rgb(0xf4, 0xec, 0xd8), tr("Sepia")),
                    (Tone::Night, Color32::from_rgb(0x1e, 0x1e, 0x21), tr("Night")),
                ] {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(76.0, 62.0), Sense::click());
                    let c = rect.center() - Vec2::new(0.0, 9.0);
                    ui.painter().circle_filled(c, 15.0, fill);
                    ui.painter().circle_stroke(c, 15.0, Stroke::new(1.0_f32, pal.border));
                    if cur_tone == t {
                        ui.painter().circle_stroke(c, 18.5, Stroke::new(2.0_f32, pal.accent));
                    }
                    let font = egui::FontId::proportional(12.0);
                    let text = fit_text(ui.painter(), label, &font, rect.width() - 4.0);
                    ui.painter().text(Pos2::new(rect.center().x, rect.bottom() - 8.0), egui::Align2::CENTER_CENTER, text, font, pal.txt_dim);
                    if resp.clicked() {
                        a.tone = Some(t);
                    }
                }
            });
            ui.add_space(6.0);
        });
        if rename {
            if let Some(pdf) = in_library {
                self.start_rename(&pdf);
            }
        }
        if close || dismiss {
            self.m_menu = None;
        }
    }
}

/// 0 → 1 over `dur` seconds from when `id` was first shown (eased out), so
/// something drawn every frame can animate in. Restarts after it has been
/// off screen.
pub(super) fn appear(ctx: &egui::Context, id: &str, dur: f64) -> f32 {
    if super::REDUCED_MOTION.load(std::sync::atomic::Ordering::Relaxed) {
        return 1.0;
    }
    let key = egui::Id::new((id, "appear"));
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    let (start, last) = ctx.data(|d| d.get_temp::<(f64, u64)>(key)).unwrap_or((now, 0));
    let start = if last + 3 < pass { now } else { start };
    ctx.data_mut(|d| d.insert_temp(key, (start, pass)));
    let t = ((now - start) / dur).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    1.0 - (1.0 - t).powi(3)
}

/// A wide touch button with its icon and label centred together, that dims
/// a little while pressed.
pub(super) fn wide_button(ui: &mut egui::Ui, pal: &Pal, ic: Option<Icon>, label: &str, fill: Color32, ink: Color32, size: Vec2, strong: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let pressed = ui.ctx().animate_bool_with_time(resp.id.with("press"), resp.is_pointer_button_down_on(), super::motion(0.08));
    let p = ui.painter();
    let r = rect.shrink(pressed * 1.5);
    let radius = CornerRadius::same((r.height() / 2.0).min(255.0) as u8);
    p.rect_filled(r, radius, fill.gamma_multiply(1.0 - 0.15 * pressed));
    if fill == Color32::TRANSPARENT || fill == pal.card {
        p.rect_stroke(r, radius, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
    }
    let font = egui::FontId::proportional(16.0);
    let icon_w = if ic.is_some() { 26.0 } else { 0.0 };
    let text = fit_text(p, label, &font, r.width() - 40.0 - icon_w);
    let galley = p.layout_no_wrap(text, font, ink);
    let x0 = r.center().x - (icon_w + galley.size().x) / 2.0;
    if let Some(ic) = ic {
        icon::draw(p, ic, Rect::from_center_size(Pos2::new(x0 + 9.0, r.center().y), Vec2::splat(18.0)), ink);
    }
    let pos = Pos2::new(x0 + icon_w, r.center().y - galley.size().y / 2.0);
    if strong {
        // A faux-bold: the label drawn twice, a hair apart.
        p.galley(pos + Vec2::new(0.4, 0.0), galley.clone(), ink);
    }
    p.galley(pos, galley, ink);
    resp
}
