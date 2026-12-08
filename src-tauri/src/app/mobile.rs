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
    pub tone: Option<Tone>,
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
        let ppp = ctx.pixels_per_point();
        let (t, b) = platform::system_bar_px();
        (t / ppp, b / ppp)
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
        let mut pick_theme: Option<&str> = None;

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
                        let more = touch_icon(ui, &pal, Icon::DotsV, pal.txt, false);
                        let more_id = ui.make_persistent_id("m-lib-more");
                        if more.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(more_id));
                        }
                        egui::popup_below_widget(ui, more_id, &more, egui::PopupCloseBehavior::CloseOnClick, |ui| {
                            ui.set_min_width(200.0);
                            ui.spacing_mut().button_padding = Vec2::new(10.0, 9.0);
                            if ui.button("Open a PDF").clicked() {
                                want_open = true;
                            }
                            if ui.button("Export library").clicked() {
                                want_export = true;
                            }
                            ui.separator();
                            ui.label(egui::RichText::new("Theme").color(pal.txt_dim).size(11.0));
                            for (name, label) in [("dark", "Dark"), ("light", "Light"), ("sepia", "Sepia")] {
                                if ui.selectable_label(self.data.theme == name || (name == "dark" && self.data.theme.is_empty()), label).clicked() {
                                    pick_theme = Some(name);
                                }
                            }
                        });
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
                            .hint_text(egui::RichText::new("Search your library").color(pal.txt_dim.gamma_multiply(0.6))),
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
                egui::ScrollArea::vertical().id_salt("m-lib").auto_shrink([false, false]).show(ui, |ui| {
                    self.ui_mobile_filters(ui);
                    ui.add_space(14.0);
                    let pdfs = self.filtered_pdfs();
                    if matches!(self.filter, Filter::All) && self.search.is_empty() {
                        self.ui_mobile_continue(ui);
                    }
                    if pdfs.is_empty() {
                        ui.add_space(50.0);
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new(if self.search.is_empty() { "Nothing here yet" } else { "No matches" }).color(pal.txt).size(15.0));
                        });
                        return;
                    }
                    let title = match &self.filter {
                        Filter::All => "All documents".to_string(),
                        Filter::Unsorted => "Unsorted".to_string(),
                        Filter::Topic(id) => self.data.topic(id).map(|t| t.name.clone()).unwrap_or_default(),
                        Filter::Tag(id) => self.data.tag(id).map(|t| t.name.clone()).unwrap_or_default(),
                    };
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(title).color(pal.txt).size(15.0).strong());
                        ui.label(egui::RichText::new(pdfs.len().to_string()).color(pal.txt_dim).size(13.0));
                    });
                    ui.add_space(10.0);
                    let gap = 12.0;
                    let avail = ui.available_width();
                    let cols = (((avail + gap) / (150.0 + gap)).floor() as usize).max(2);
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
                    ui.add_space(90.0); // room above the floating button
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
                    icon::draw(p, Icon::Plus, rect.shrink(16.0), Color32::BLACK);
                    if resp.clicked() {
                        want_add = true;
                    }
                });
        }

        if let Some(t) = pick_theme {
            self.set_theme(ctx, t);
        }
        if want_open {
            self.open_dialog(ctx);
        }
        if want_add {
            self.add_dialog(ctx);
        }
        if want_export {
            if let Some(path) = platform::save_as("folio-library.json", "JSON", "json", None) {
                match serde_json::to_string_pretty(&self.data).map(|js| std::fs::write(&path, js)) {
                    Ok(Ok(())) => self.notify(ctx, ToastKind::Success, "Library exported", Some(path.display().to_string())),
                    _ => self.notify(ctx, ToastKind::Error, "Couldn't export the library", None),
                }
            }
        }
        // Back (Escape on Android): close search, then clear the filter, then
        // leave the app as Android users expect.
        if self.browser.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.m_search {
                self.m_search = false;
                self.search.clear();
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
        egui::ScrollArea::horizontal().id_salt("m-chips").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if browser::chip(ui, &pal, "All", matches!(self.filter, Filter::All), None).clicked() {
                    set = Some(Filter::All);
                }
                let unsorted = self.data.pdfs.iter().any(|p| p.topic_ids.is_empty());
                if unsorted && browser::chip(ui, &pal, "Unsorted", matches!(self.filter, Filter::Unsorted), None).clicked() {
                    set = Some(Filter::Unsorted);
                }
                for t in &self.data.topics {
                    let active = matches!(&self.filter, Filter::Topic(id) if id == &t.id);
                    if browser::chip(ui, &pal, &t.name, active, Some(parse_hex(&t.color))).clicked() {
                        set = Some(if active { Filter::All } else { Filter::Topic(t.id.clone()) });
                    }
                }
                for t in &self.data.tags {
                    let active = matches!(&self.filter, Filter::Tag(id) if id == &t.id);
                    if browser::chip(ui, &pal, &format!("#{}", t.name), active, Some(parse_hex(&t.color))).clicked() {
                        set = Some(if active { Filter::All } else { Filter::Tag(t.id.clone()) });
                    }
                }
            });
        });
        if let Some(f) = set {
            self.filter = f;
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
        recent.truncate(8);
        ui.label(egui::RichText::new("Continue reading").color(pal.txt).size(15.0).strong());
        ui.add_space(8.0);
        let card_w = (ui.available_width() * 0.82).min(300.0);
        let mut open = None;
        egui::ScrollArea::horizontal().id_salt("m-recent").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (pdf, pos) in &recent {
                    self.ensure_cover(pdf);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(card_w, 96.0), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(rect, CornerRadius::same(12), if resp.is_pointer_button_down_on() { pal.card_hov } else { pal.card });
                    p.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                    let cover = Rect::from_min_size(rect.min + Vec2::new(10.0, 10.0), Vec2::new(54.0, 76.0));
                    p.rect_filled(cover, CornerRadius::same(3), Color32::WHITE);
                    if let Some(Cover::Ready(tex)) = self.covers.get(&pdf.id) {
                        p.image(tex.id(), cover, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    } else {
                        icon::draw(p, Icon::File, cover.shrink(13.0), pal.txt_dim);
                    }
                    let x = cover.right() + 12.0;
                    let w = rect.right() - x - 12.0;
                    let font = egui::FontId::proportional(14.0);
                    p.text(Pos2::new(x, rect.top() + 14.0), egui::Align2::LEFT_TOP, fit_text(p, &pdf.name, &font, w), font, pal.txt);
                    let pct = (pos.progress() * 100.0).round() as i32;
                    p.text(Pos2::new(x, rect.top() + 38.0), egui::Align2::LEFT_TOP, format!("Page {} of {} · {pct}%", pos.page, pos.pages), egui::FontId::proportional(12.0), pal.txt_dim);
                    let track = Rect::from_min_size(Pos2::new(x, rect.bottom() - 22.0), Vec2::new(w, 4.0));
                    p.rect_filled(track, CornerRadius::same(2), pal.border);
                    p.rect_filled(Rect::from_min_size(track.min, Vec2::new(w * pos.progress().max(0.02), 4.0)), CornerRadius::same(2), pal.accent);
                    if resp.clicked() {
                        open = Some(pdf.clone());
                    }
                }
            });
        });
        ui.add_space(20.0);
        if let Some(pdf) = open {
            self.open_reader(&pdf);
        }
    }

    // ── Reader ──────────────────────────────────────────────────────────────

    /// The reader's touch bars (top and bottom). Returns what was asked for.
    pub(super) fn ui_mobile_reader_bars(&mut self, ctx: &egui::Context) -> ReaderActions {
        let pal = self.pal;
        let mut a = ReaderActions::default();
        // Reading with the bars hidden (tap the page to bring them back).
        if self.m_immersive {
            return a;
        }
        let unsaved = self.reader_unsaved();
        let cur_tone = self.tone;
        let mut toggle_sheet = false;
        let Some(r) = &mut self.reader else { return a };

        egui::TopBottomPanel::top("m-reader-top")
            .exact_height(TOP_H)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(4, 0)))
            .show(ctx, |ui| {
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
                        let more_id = ui.make_persistent_id("m-reader-more");
                        if more.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(more_id));
                        }
                        egui::popup_below_widget(ui, more_id, &more, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                            ui.set_min_width(230.0);
                            ui.spacing_mut().button_padding = Vec2::new(10.0, 9.0);
                            let mut close = false;
                            if ui.add_enabled(unsaved && !r.saving, egui::Button::new("Save highlights into the PDF")).clicked() {
                                a.save = true;
                                close = true;
                            }
                            if ui.button("Save an annotated copy").clicked() {
                                a.save_copy = true;
                                close = true;
                            }
                            ui.separator();
                            ui.horizontal(|ui| {
                                if ui.add_enabled(!r.undo.is_empty(), egui::Button::new("Undo")).clicked() {
                                    a.undo = true;
                                }
                                if ui.add_enabled(!r.redo.is_empty(), egui::Button::new("Redo")).clicked() {
                                    a.redo = true;
                                }
                            });
                            ui.separator();
                            if ui.selectable_label(r.fit == Some(Fit::Width), "Fit width").clicked() {
                                a.fit = Some(Fit::Width);
                                close = true;
                            }
                            if ui.selectable_label(r.fit == Some(Fit::Page), "Fit page").clicked() {
                                a.fit = Some(Fit::Page);
                                close = true;
                            }
                            ui.separator();
                            ui.label(egui::RichText::new("Page colour").color(pal.txt_dim).size(11.0));
                            ui.horizontal(|ui| {
                                for (t, fill, label) in [
                                    (Tone::Normal, Color32::WHITE, "Normal"),
                                    (Tone::Sepia, Color32::from_rgb(0xf4, 0xec, 0xd8), "Sepia"),
                                    (Tone::Night, Color32::from_rgb(0x1e, 0x1e, 0x21), "Night"),
                                ] {
                                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(66.0, 52.0), Sense::click());
                                    let c = rect.center() - Vec2::new(0.0, 8.0);
                                    ui.painter().circle_filled(c, 13.0, fill);
                                    ui.painter().circle_stroke(c, 13.0, Stroke::new(1.0_f32, pal.border));
                                    if cur_tone == t {
                                        ui.painter().circle_stroke(c, 16.0, Stroke::new(2.0_f32, pal.accent));
                                    }
                                    ui.painter().text(Pos2::new(rect.center().x, rect.bottom() - 7.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), pal.txt_dim);
                                    if resp.clicked() {
                                        a.tone = Some(t);
                                    }
                                }
                            });
                            if close {
                                ui.memory_mut(|m| m.close_popup());
                            }
                        });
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
        if r.tool == ReaderTool::Highlight || has_sel {
            egui::TopBottomPanel::bottom("m-reader-sub")
                .exact_height(48.0)
                .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(16, 0)))
                .show_separator_line(false)
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        if r.tool == ReaderTool::Highlight {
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
                                    egui::RichText::new("Copy").size(14.0),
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
            .show(ctx, |ui| {
                let w = ui.available_width();
                let items: [(Icon, bool); 5] = [
                    (Icon::Contents, self.show_outline),
                    (Icon::Hand, r.tool == ReaderTool::Pan),
                    (Icon::Cursor, r.tool == ReaderTool::Select),
                    (Icon::Marker, r.tool == ReaderTool::Highlight),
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
