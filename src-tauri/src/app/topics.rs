//! "Organize by topic", on screen: the offer in the library ("Want Folio to
//! organize your documents by topic?"), reading the documents, and the list
//! of suggested topics to keep or leave out. Nothing changes until the user
//! says so, and it only ever adds: documents keep the topics they had. The
//! suggestions themselves come from `crate::organize`.

use super::*;
use crate::organize::{self, DocProfile, Suggestion};

pub(super) enum Organize {
    /// Reading the documents: how many were asked for, and what came back.
    Reading { want: usize, got: HashMap<String, Option<DocProfile>> },
    /// The suggestions, and which ones are ticked.
    Review { suggestions: Vec<Suggestion>, keep: Vec<bool> },
    /// Nothing in common was found.
    Nothing,
}

/// Fewest documents (and unsorted ones) before Folio offers to organize.
const OFFER_DOCS: usize = 4;
const OFFER_UNSORTED: usize = 3;

impl Folio {
    /// Read every document in the library, then suggest topics.
    pub(super) fn start_organize(&mut self) {
        self.data.organize_asked = true;
        self.save();
        let docs: Vec<(String, String)> = self
            .data
            .pdfs
            .iter()
            .filter(|p| p.exists && std::path::Path::new(&p.path).is_file())
            .map(|p| (p.id.clone(), p.path.clone()))
            .collect();
        if docs.len() < 2 {
            self.organize = Some(Organize::Nothing);
            return;
        }
        self.organize = Some(Organize::Reading { want: docs.len(), got: HashMap::new() });
        for (id, path) in docs {
            // Already read for search: no need to read it again.
            let size = self.data.pdfs.iter().find(|p| p.id == id).map_or(0, |p| p.size);
            if !self.index.needs(&id, size) {
                if let Some(m) = self.index.docs.get(&id) {
                    let profile = m.profile();
                    self.organize_profile(id, Some(profile));
                    continue;
                }
            }
            self.worker.send(Req::Profile { id, path });
        }
    }

    /// A document has been read.
    pub(super) fn organize_profile(&mut self, id: String, profile: Option<DocProfile>) {
        let Some(Organize::Reading { want, got }) = &mut self.organize else { return };
        got.insert(id, profile);
        if got.len() < *want {
            return;
        }
        let got = std::mem::take(got);
        let names: Vec<(String, String, Vec<String>)> = self
            .data
            .pdfs
            .iter()
            .map(|p| {
                let file = std::path::Path::new(&p.path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| p.name.clone());
                (p.id.clone(), file, p.topic_ids.clone())
            })
            .collect();
        let inputs: Vec<organize::Input> = names
            .iter()
            .filter_map(|(id, file, topics)| {
                let profile = got.get(id)?.as_ref()?;
                Some(organize::Input { id, file_name: file, profile, topics })
            })
            .collect();
        let existing: Vec<(String, String)> = self.data.topics.iter().map(|t| (t.id.clone(), t.name.clone())).collect();
        let suggestions = organize::suggest(&inputs, &existing);
        self.organize = Some(if suggestions.is_empty() {
            Organize::Nothing
        } else {
            let keep = vec![true; suggestions.len()];
            Organize::Review { suggestions, keep }
        });
    }

    /// Put the ticked documents into the ticked topics, making new topics
    /// as needed.
    fn apply_organize(&mut self, ctx: &egui::Context) {
        let Some(Organize::Review { suggestions, keep }) = self.organize.take() else { return };
        let mut moved: HashSet<String> = HashSet::new();
        let mut topics_used = 0;
        for (s, _) in suggestions.into_iter().zip(keep).filter(|(_, k)| *k) {
            let tid = match s.existing {
                Some(id) if self.data.topic(&id).is_some() => id,
                _ => {
                    let id = uuid::Uuid::new_v4().to_string();
                    let color = PALETTE[self.data.topics.len() % PALETTE.len()].to_string();
                    self.data.topics.push(Topic { id: id.clone(), name: one_line(&s.name), color });
                    id
                }
            };
            topics_used += 1;
            for p in self.data.pdfs.iter_mut().filter(|p| s.docs.contains(&p.id)) {
                if !p.in_topic(&tid) {
                    p.topic_ids.push(tid.clone());
                    moved.insert(p.id.clone());
                }
            }
        }
        self.save();
        self.lib_layout = LibLayout::Grouped;
        self.filter = Filter::All;
        let msg = match (moved.len(), topics_used) {
            (1, 1) => tr("1 document sorted into 1 topic").to_string(),
            (d, 1) => trf!("{d} documents sorted into 1 topic", d = d),
            (1, t) => trf!("1 document sorted into {t} topics", t = t),
            (d, t) => trf!("{d} documents sorted into {t} topics", d = d, t = t),
        };
        self.notify(ctx, ToastKind::Success, &msg, Some(tr("Rename or delete topics any time.").to_string()));
    }

    /// The offer at the top of the library, once there's enough to sort.
    pub(super) fn ui_organize_offer(&mut self, ui: &mut egui::Ui) {
        if self.data.organize_asked || self.organize.is_some() {
            return;
        }
        let docs = self.data.pdfs.iter().filter(|p| p.exists).count();
        let unsorted = self.data.pdfs.iter().filter(|p| p.exists && p.topic_ids.is_empty()).count();
        if docs < OFFER_DOCS || unsorted < OFFER_UNSORTED {
            return;
        }
        let pal = self.pal;
        let mobile = self.mobile;
        let (mut yes, mut no) = (false, false);
        egui::Frame::new()
            .fill(pal.card)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let text = |ui: &mut egui::Ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.add(egui::Label::new(egui::RichText::new(tr("Want Folio to organize your documents by topic?")).color(pal.txt).size(14.5).strong()).wrap());
                        ui.add(egui::Label::new(egui::RichText::new(tr("It reads titles, keywords and first pages, and suggests topics. A document can go in several. Nothing changes until you say so.")).color(pal.txt_dim).size(12.5)).wrap());
                    });
                };
                let badge = |ui: &mut egui::Ui| {
                    let (bg, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    ui.painter().rect_filled(bg, CornerRadius::same(9), pal.accent.gamma_multiply(0.16));
                    icon::draw(ui.painter(), Icon::Organize, bg.shrink(8.0), pal.accent);
                };
                if mobile {
                    ui.horizontal_top(|ui| {
                        badge(ui);
                        ui.add_space(4.0);
                        text(ui);
                    });
                    ui.add_space(12.0);
                    let w = ((ui.available_width() - 10.0) / 2.0).floor();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let b = egui::Button::new(egui::RichText::new(tr("Not now")).color(pal.txt).size(15.0)).fill(pal.panel).corner_radius(CornerRadius::same(12));
                        no = ui.add_sized(Vec2::new(w, 46.0), b).clicked();
                        let b = egui::Button::new(egui::RichText::new(tr("Organize")).color(Color32::BLACK).size(15.0).strong()).fill(pal.accent).corner_radius(CornerRadius::same(12));
                        yes = ui.add_sized(Vec2::new(w, 46.0), b).clicked();
                    });
                } else {
                    let buttons_w = 200.0;
                    ui.horizontal_top(|ui| {
                        badge(ui);
                        ui.add_space(6.0);
                        let w = (ui.available_width() - buttons_w - 12.0).max(120.0);
                        ui.allocate_ui_with_layout(Vec2::new(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_max_width(w);
                            text(ui);
                        });
                        // A fixed-height box: a right-to-left layout would
                        // otherwise stretch to all the height it is offered.
                        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 36.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let b = egui::Button::new(egui::RichText::new(tr("Organize")).color(Color32::BLACK).strong())
                                .fill(pal.accent)
                                .min_size(Vec2::new(96.0, 32.0))
                                .corner_radius(CornerRadius::same(7));
                            yes = ui.add(b).clicked();
                            let b = egui::Button::new(egui::RichText::new(tr("Not now")).color(pal.txt)).min_size(Vec2::new(84.0, 32.0)).corner_radius(CornerRadius::same(7));
                            no = ui.add(b).clicked();
                        });
                    });
                }
            });
        ui.add_space(16.0);
        if yes {
            self.start_organize();
        } else if no {
            self.data.organize_asked = true;
            self.save();
            self.toast(ui.ctx(), tr("You'll find it under Topics whenever you want it."));
        }
    }

    /// The organize dialog: reading, the suggestions, or "nothing found".
    pub(super) fn ui_organize(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let mobile = self.mobile;
        let Some(stage) = &mut self.organize else { return };
        let mut dismiss = backdrop(ctx, "organize-backdrop");
        dismiss |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut apply = false;
        let names: HashMap<String, String> = self.data.pdfs.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
        let topic_colors: HashMap<String, String> = self.data.topics.iter().map(|t| (t.id.clone(), t.color.clone())).collect();
        dialog(ctx, &pal, "organize", |ui| match stage {
            Organize::Reading { want, got } => {
                dialog_header(ui, &pal, Icon::Organize, pal.accent, tr("Reading your documents…"), Some(&trf!("{n} of {total}", n = got.len(), total = *want)));
                let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
                ui.painter().rect_filled(bar, CornerRadius::same(3), pal.border);
                let f = got.len() as f32 / (*want).max(1) as f32;
                ui.painter().rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * f.max(0.03), bar.height())), CornerRadius::same(3), pal.accent);
                ui.add_space(14.0);
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = egui::Button::new(egui::RichText::new(tr("Cancel")).color(pal.txt)).min_size(Vec2::new(84.0, if mobile { 46.0 } else { 30.0 })).corner_radius(CornerRadius::same(7));
                    dismiss |= ui.add(b).clicked();
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            Organize::Nothing => {
                dialog_header(ui, &pal, Icon::Info, pal.txt_dim, tr("No shared topics found"), Some(tr("Folio looks for subjects several documents have in common. Add more documents, or make topics yourself.")));
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = egui::Button::new(egui::RichText::new(tr("OK")).color(Color32::BLACK).strong()).fill(pal.accent).min_size(Vec2::new(84.0, if mobile { 46.0 } else { 30.0 })).corner_radius(CornerRadius::same(7));
                    dismiss |= ui.add(b).clicked();
                });
            }
            Organize::Review { suggestions, keep } => {
                dialog_header(ui, &pal, Icon::Organize, pal.accent, tr("Suggested topics"), Some(tr("Untick any you don't want. A document can be in more than one topic.")));
                let max_h = (ui.ctx().screen_rect().height() * 0.5).clamp(160.0, 420.0);
                egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for (s, k) in suggestions.iter().zip(keep.iter_mut()) {
                        let tint = s.existing.as_ref().and_then(|id| topic_colors.get(id)).map_or(pal.accent, |c| parse_hex(c));
                        if suggestion_row(ui, &pal, s, *k, tint, &names, mobile).clicked() {
                            *k = !*k;
                        }
                    }
                });
                let any = keep.iter().any(|k| *k);
                let (ok, cancel) = dialog_buttons(ui, &pal, tr("Organize"), any, false);
                apply |= ok;
                dismiss |= cancel;
            }
        });
        if apply {
            self.apply_organize(ctx);
        } else if dismiss {
            self.organize = None;
        }
    }

    /// A quiet action row in the sidebar (icon and label, tinted on hover).
    pub(super) fn sidebar_action(&self, ui: &mut egui::Ui, ic: Icon, label: &str) -> egui::Response {
        let pal = self.pal;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
        let hov = resp.hovered();
        if hov {
            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.card_hov);
        }
        let c = if hov { pal.accent } else { pal.txt_dim };
        icon::draw(ui.painter(), ic, Rect::from_center_size(Pos2::new(rect.left() + 16.0, rect.center().y), Vec2::splat(14.0)), c);
        let font = egui::FontId::proportional(12.0);
        let text = fit_text(ui.painter(), label, &font, rect.width() - 36.0);
        ui.painter().text(Pos2::new(rect.left() + 30.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font, c);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }
}

/// One suggested topic: a tick box, its name, how many documents, and the
/// first few of them.
fn suggestion_row(ui: &mut egui::Ui, pal: &Pal, s: &Suggestion, on: bool, tint: Color32, names: &HashMap<String, String>, mobile: bool) -> egui::Response {
    let h = if mobile { 60.0 } else { 50.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    let p = ui.painter();
    if resp.hovered() || resp.is_pointer_button_down_on() {
        p.rect_filled(rect, CornerRadius::same(8), pal.card_hov);
    }
    // The tick box, with a drawn check (the font has no ✓).
    let bx = Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), Vec2::splat(18.0));
    if on {
        p.rect_filled(bx, CornerRadius::same(4), pal.accent);
        let pts = [bx.left_center() + Vec2::new(4.0, 0.5), Pos2::new(bx.left() + 7.5, bx.bottom() - 5.0), Pos2::new(bx.right() - 4.0, bx.top() + 5.0)];
        p.line_segment([pts[0], pts[1]], Stroke::new(2.0_f32, Color32::BLACK));
        p.line_segment([pts[1], pts[2]], Stroke::new(2.0_f32, Color32::BLACK));
    } else {
        p.rect_stroke(bx, CornerRadius::same(4), Stroke::new(1.5_f32, pal.txt_dim), egui::StrokeKind::Inside);
    }
    let ir = Rect::from_center_size(Pos2::new(rect.left() + 46.0, rect.top() + h * 0.34), Vec2::splat(16.0));
    icon::draw(p, Icon::Folder, ir, tint);
    let x = rect.left() + 62.0;
    let count = match s.docs.len() {
        1 => tr("1 document").to_string(),
        n => trf!("{n} documents", n = n),
    };
    let count = if s.existing.is_some() { format!("{count} · {}", tr("existing")) } else { count };
    let small = egui::FontId::proportional(11.5);
    let count_w = p.layout_no_wrap(count.clone(), small.clone(), pal.txt_dim).size().x;
    p.text(Pos2::new(rect.right() - 8.0, ir.center().y), egui::Align2::RIGHT_CENTER, &count, small.clone(), pal.txt_dim);
    let name_font = egui::FontId::proportional(14.0);
    let name_w = (rect.right() - 8.0 - count_w - 12.0 - x).max(20.0);
    let name = fit_text(p, &s.name, &name_font, name_w);
    p.text(Pos2::new(x, ir.center().y), egui::Align2::LEFT_CENTER, name, name_font, if on { pal.txt } else { pal.txt_dim });
    let docs: Vec<String> = s.docs.iter().filter_map(|id| names.get(id)).map(|n| one_line(n)).collect();
    let list = fit_text(p, &docs.join(", "), &small, rect.right() - 8.0 - x);
    p.text(Pos2::new(x, rect.top() + h * 0.72), egui::Align2::LEFT_CENTER, list, small, pal.txt_dim.gamma_multiply(0.85));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}
