//! "Organize by topic", on screen: the offer in the library ("Want Folio to
//! organize your documents by topic?"), reading the documents, and the list
//! of suggested topics to keep or leave out. Nothing changes until the user
//! says so, and it only ever adds: documents keep the topics they had. The
//! suggestions themselves come from `crate::organize`.

use super::*;

/// With more topics than this, the sidebar offers to find one by name.
const TOPIC_FILTER_FROM: usize = 12;

use crate::organize::{self, Detail, DocProfile, Facet, Options, Suggestion};

pub(super) enum Organize {
    /// "How should Folio organize?": what to sort by, and how finely.
    Survey(Options),
    /// Reading the documents: which were asked for, what came back, and the
    /// name of the last one read.
    Reading { opts: Options, want: HashSet<String>, got: HashMap<String, Option<DocProfile>>, last: String },
    /// Working out the topics, step by step, on a thread of its own.
    Thinking { opts: Options, since: f64, rx: std::sync::mpsc::Receiver<Vec<Suggestion>>, result: Option<Vec<Suggestion>> },
    /// The suggestions, and which ones are ticked.
    Review { opts: Options, suggestions: Vec<Suggestion>, keep: Vec<bool> },
    /// Nothing in common was found.
    Nothing(Options),
}

/// What the last "Organize" did, so it can be taken back.
pub(super) struct OrganizeUndo {
    /// Topics it made.
    created: Vec<String>,
    /// Documents it put in topics: (document, topic).
    added: Vec<(String, String)>,
    /// Cross references it made: (topic, topic it was shown in).
    linked: Vec<(String, String)>,
    /// What to say about it.
    summary: String,
    /// The answers it was made with, to start from when trying again.
    opts: Options,
}

/// A topic being dragged in the sidebar, and what it rests on: a topic, which
/// part of its row, and since when.
pub(super) struct TopicDrag {
    pub(super) id: String,
    hover: Option<(String, Zone, f64)>,
}

/// Where on a topic's row the dragged topic is: its top edge (before it),
/// its middle (inside it) or its bottom edge (after it).
#[derive(Clone, Copy, PartialEq)]
enum Zone {
    Before,
    Into,
    After,
}

/// Where the dragged topic would go if let go now.
struct DropPlan {
    target: String,
    zone: Zone,
    /// Inside, as a cross reference: shown there too, staying at home
    /// (Ctrl or Alt held).
    link: bool,
    /// Inside needs the pointer to rest a moment; this is how far along.
    progress: f32,
    ready: bool,
}

/// How long the pointer rests on a topic before "inside" is offered.
const DWELL_S: f64 = 0.8;

impl TopicDrag {
    fn plan(&self, now: f64, link: bool) -> Option<DropPlan> {
        let (target, zone, since) = self.hover.clone()?;
        let progress = if zone == Zone::Into { ((now - since) / DWELL_S).clamp(0.0, 1.0) as f32 } else { 1.0 };
        Some(DropPlan { target, zone, link: link && zone == Zone::Into, progress, ready: progress >= 1.0 })
    }
}

/// A topic row as drawn this frame, for finding where a drag points. The
/// preview of a topic going inside counts as part of its new parent.
struct DropRow {
    id: String,
    rect: Rect,
    #[allow(dead_code)]
    depth: usize,
    open_branch: bool,
    ghost: bool,
}

/// What was picked in a topic's menu.
enum TopicAction {
    Open,
    NewSub,
    Rename,
    Delete,
    Colour(String),
    Move(Option<String>),
    /// Show it inside another topic too, or stop.
    Also(String, bool),
    /// From a cross reference: go to the topic where it lives.
    Home,
}

/// A rectangle outlined in dashes (a place something would go).
pub(super) fn dashed_rect(p: &egui::Painter, r: Rect, stroke: Stroke) {
    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    p.extend(egui::Shape::dashed_line(&pts, stroke, 4.0, 3.0));
}

/// Fewest documents (and unsorted ones) before Folio offers to organize.
const OFFER_DOCS: usize = 4;
const OFFER_UNSORTED: usize = 3;
/// How long each step of the analysis stays on screen, in seconds.
const STEP_S: f64 = 0.7;

/// The steps shown while organizing, for these answers. The first is
/// reading the documents.
fn steps(o: &Options) -> Vec<&'static str> {
    let mut v = vec![tr("Reading titles, chapters and first pages")];
    if o.subject {
        v.push(tr("Finding fields of study"));
        if o.detail != Detail::Broad {
            v.push(tr("Looking for subjects documents share"));
        }
    }
    if o.author {
        v.push(tr("Matching authors"));
    }
    if o.kind {
        v.push(tr("Telling books, papers and slides apart"));
    }
    if o.language {
        v.push(tr("Recognising languages"));
    }
    if o.decade {
        v.push(tr("Dating documents"));
    }
    if o.publisher || o.series {
        v.push(tr("Finding publishers and series"));
    }
    if o.subject && o.gather {
        v.push(tr("Comparing documents with each other"));
    }
    if o.nest {
        v.push(tr("Arranging topics inside each other"));
    }
    v.push(tr("Checking the suggestions"));
    v
}

impl Folio {
    /// Ask how to organize (starting from the last answers).
    pub(super) fn start_organize(&mut self) {
        self.data.organize_asked = true;
        self.save();
        self.organize = Some(Organize::Survey(self.data.organize_opts.clone()));
    }

    /// Read every document to sort, then work out topics.
    fn begin_organize(&mut self, opts: Options) {
        self.data.organize_opts = opts.clone();
        self.save();
        let docs: Vec<(String, String)> = self
            .data
            .pdfs
            .iter()
            .filter(|p| p.exists && std::path::Path::new(&p.path).is_file())
            .filter(|p| !opts.only_unsorted || p.topic_ids.is_empty())
            .map(|p| (p.id.clone(), p.path.clone()))
            .collect();
        if docs.len() < 2 {
            self.organize = Some(Organize::Nothing(opts));
            return;
        }
        let want: HashSet<String> = docs.iter().map(|(id, _)| id.clone()).collect();
        self.organize = Some(Organize::Reading { opts, want, got: HashMap::new(), last: String::new() });
        for (id, path) in docs {
            // Already read for search (by this Folio, with page counts and
            // chapters): no need to read it again.
            let size = self.data.pdfs.iter().find(|p| p.id == id).map_or(0, |p| p.size);
            if !self.index.needs(&id, size) {
                if let Some(m) = self.index.docs.get(&id).filter(|m| m.pages > 0) {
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
        let Some(Organize::Reading { want, got, last, .. }) = &mut self.organize else { return };
        if !want.contains(&id) {
            return;
        }
        if let Some(p) = self.data.pdfs.iter().find(|p| p.id == id) {
            *last = p.name.clone();
        }
        got.insert(id, profile);
        if got.len() < want.len() {
            return;
        }
        let Some(Organize::Reading { opts, got, .. }) = self.organize.take() else { return };
        // Owned copies for the thread.
        let docs: Vec<(String, String, DocProfile, Vec<String>)> = self
            .data
            .pdfs
            .iter()
            .filter_map(|p| {
                let profile = got.get(&p.id)?.clone()?;
                let file = std::path::Path::new(&p.path).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| p.name.clone());
                Some((p.id.clone(), file, profile, p.topic_ids.clone()))
            })
            .collect();
        let existing: Vec<(String, String)> = self.data.topics.iter().map(|t| (t.id.clone(), t.name.clone())).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let o = opts.clone();
        std::thread::spawn(move || {
            let inputs: Vec<organize::Input> = docs.iter().map(|(id, file, profile, topics)| organize::Input { id, file_name: file, profile, topics }).collect();
            let _ = tx.send(organize::suggest_with(&inputs, &existing, &o));
        });
        self.organize = Some(Organize::Thinking { opts, since: -1.0, rx, result: None });
    }

    /// Put the ticked documents into the ticked topics, making new topics
    /// (inside their parents) as needed. Remembers what it did, to undo.
    fn apply_organize(&mut self, ctx: &egui::Context) {
        let Some(Organize::Review { opts, suggestions, keep }) = self.organize.take() else { return };
        let mut ids: Vec<Option<String>> = vec![None; suggestions.len()];
        let mut undo = OrganizeUndo { created: Vec::new(), added: Vec::new(), linked: Vec::new(), summary: String::new(), opts };
        let mut moved: HashSet<String> = HashSet::new();
        let mut topics_used = 0;
        for (i, s) in suggestions.iter().enumerate() {
            if !keep[i] {
                continue;
            }
            // Inside the nearest ticked parent.
            let mut parent = s.parent;
            while let Some(p) = parent {
                if keep[p] {
                    break;
                }
                parent = suggestions[p].parent;
            }
            let parent_id = parent.and_then(|p| ids[p].clone());
            let tid = match &s.existing {
                Some(id) if self.data.topic(id).is_some() => id.clone(),
                _ => {
                    let id = uuid::Uuid::new_v4().to_string();
                    let color = match parent_id.as_deref().and_then(|p| self.data.topic(p)) {
                        Some(t) => t.color.clone(),
                        None => PALETTE[self.data.topics.iter().filter(|t| t.parent.is_none()).count() % PALETTE.len()].to_string(),
                    };
                    self.data.topics.push(Topic::new(id.clone(), one_line(&s.name), color, parent_id.clone()));
                    undo.created.push(id.clone());
                    id
                }
            };
            ids[i] = Some(tid.clone());
            topics_used += 1;
            for p in self.data.pdfs.iter_mut().filter(|p| s.docs.contains(&p.id)) {
                if !p.in_topic(&tid) {
                    p.topic_ids.push(tid.clone());
                    undo.added.push((p.id.clone(), tid.clone()));
                    moved.insert(p.id.clone());
                }
            }
        }
        // Cross references, once every topic is there.
        for (i, s) in suggestions.iter().enumerate() {
            let Some(tid) = ids[i].clone() else { continue };
            for &a in &s.also {
                if let Some(host) = ids.get(a).cloned().flatten() {
                    if !self.data.topic(&tid).is_some_and(|t| t.also.contains(&host)) && self.data.set_also(&tid, &host, true) {
                        undo.linked.push((tid.clone(), host));
                    }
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
        undo.summary = msg.clone();
        self.organize_undo = Some(undo);
        self.notify(ctx, ToastKind::Success, &msg, Some(tr("You can undo it from the library.").to_string()));
    }

    /// Take back the last "Organize": out of the topics it filled, and the
    /// topics it made are deleted (anything put inside them since moves up).
    fn undo_organize(&mut self) -> Option<Options> {
        let undo = self.organize_undo.take()?;
        for (topic, host) in &undo.linked {
            self.data.set_also(topic, host, false);
        }
        for (doc, topic) in &undo.added {
            if let Some(p) = self.data.pdfs.iter_mut().find(|p| &p.id == doc) {
                p.topic_ids.retain(|t| t != topic);
            }
        }
        let made: HashSet<&String> = undo.created.iter().collect();
        // Topics the user made inside them since: up to the first survivor.
        let parents: HashMap<String, Option<String>> = self.data.topics.iter().map(|t| (t.id.clone(), t.parent.clone())).collect();
        for t in self.data.topics.iter_mut().filter(|t| !made.contains(&t.id)) {
            let mut up = t.parent.clone();
            while let Some(p) = up.clone() {
                if !made.contains(&p) {
                    break;
                }
                up = parents.get(&p).cloned().flatten();
            }
            t.parent = up;
        }
        self.data.topics.retain(|t| !made.contains(&t.id));
        self.data.mend_topic_tree();
        for p in &mut self.data.pdfs {
            p.topic_ids.retain(|t| !made.contains(t));
        }
        if matches!(&self.filter, Filter::Topic(id) if made.contains(id)) {
            self.filter = Filter::All;
        }
        self.save();
        Some(undo.opts)
    }

    /// At the top of the library: the offer to organize, or, just after
    /// organizing, a way to take it back or try other settings.
    pub(super) fn ui_organize_offer(&mut self, ui: &mut egui::Ui) {
        if self.organize_undo.is_some() {
            self.ui_organize_done(ui);
            return;
        }
        if self.data.organize_asked || self.organize.is_some() {
            return;
        }
        let docs = self.data.pdfs.iter().filter(|p| p.exists).count();
        let unsorted = self.data.pdfs.iter().filter(|p| p.exists && p.topic_ids.is_empty()).count();
        if docs < OFFER_DOCS || unsorted < OFFER_UNSORTED {
            return;
        }
        let (yes, no) = self.banner(
            ui,
            Icon::Organize,
            tr("Organize by topic?"),
            tr("Folio suggests topics from your documents. You review them first."),
            tr("Not now"),
            tr("Organize"),
        );
        if yes {
            self.start_organize();
        } else if no {
            self.data.organize_asked = true;
            self.save();
            self.toast(ui.ctx(), tr("It's under Topics."));
        }
    }

    /// The banner after organizing: undo, or undo and answer again.
    fn ui_organize_done(&mut self, ui: &mut egui::Ui) {
        let Some(summary) = self.organize_undo.as_ref().map(|u| u.summary.clone()) else { return };
        let pal = self.pal;
        let (again, undo) = self.banner(ui, Icon::Success, &summary, tr("Undo it or try other choices."), tr("Undo"), tr("Try again…"));
        // A quiet "keep it" to put the banner away.
        let keep = ui
            .horizontal(|ui| {
                ui.add_space(4.0);
                let l = ui.add(egui::Label::new(egui::RichText::new(tr("Keep these topics")).color(pal.txt_dim).size(12.0).underline()).sense(Sense::click()));
                l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            })
            .inner;
        ui.add_space(12.0);
        if undo {
            self.undo_organize();
            self.toast(ui.ctx(), tr("Topics put back as they were"));
        } else if again {
            if let Some(opts) = self.undo_organize() {
                self.organize = Some(Organize::Survey(opts));
            }
        } else if keep {
            self.organize_undo = None;
        }
    }

    /// A card across the top of the library: an icon, a title and a line of
    /// explanation, and two buttons. Returns (primary, secondary) clicked.
    fn banner(&self, ui: &mut egui::Ui, ic: Icon, title: &str, detail: &str, secondary: &str, primary: &str) -> (bool, bool) {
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
                        ui.add(egui::Label::new(egui::RichText::new(title).color(pal.txt).size(14.5).strong()).wrap());
                        ui.add(egui::Label::new(egui::RichText::new(detail).color(pal.txt_dim).size(12.5)).wrap());
                    });
                };
                let badge = |ui: &mut egui::Ui| {
                    let (bg, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    ui.painter().rect_filled(bg, CornerRadius::same(9), pal.accent.gamma_multiply(0.16));
                    icon::draw(ui.painter(), ic, bg.shrink(8.0), pal.accent);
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
                        let b = egui::Button::new(egui::RichText::new(secondary).color(pal.txt).size(15.0)).fill(pal.panel).corner_radius(CornerRadius::same(12));
                        no = ui.add_sized(Vec2::new(w, 46.0), b).clicked();
                        let b = egui::Button::new(egui::RichText::new(primary).color(pal.on_accent).size(15.0).strong()).fill(pal.accent).corner_radius(CornerRadius::same(12));
                        yes = ui.add_sized(Vec2::new(w, 46.0), b).clicked();
                    });
                } else {
                    let font = egui::FontId::proportional(14.0);
                    let bw = |s: &str| (ui.painter().layout_no_wrap(s.to_string(), font.clone(), pal.txt).size().x + 28.0).max(84.0);
                    let buttons_w = bw(primary) + bw(secondary) + 12.0;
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
                            let b = egui::Button::new(egui::RichText::new(primary).color(pal.on_accent).strong()).fill(pal.accent).min_size(Vec2::new(84.0, 32.0)).corner_radius(CornerRadius::same(7));
                            yes = ui.add(b).clicked();
                            let b = egui::Button::new(egui::RichText::new(secondary).color(pal.txt)).min_size(Vec2::new(84.0, 32.0)).corner_radius(CornerRadius::same(7));
                            no = ui.add(b).clicked();
                        });
                    });
                }
            });
        ui.add_space(if self.organize_undo.is_some() { 6.0 } else { 16.0 });
        (yes, no)
    }

    /// The organize dialog: the questions, the work, the suggestions, or
    /// "nothing found".
    pub(super) fn ui_organize(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let mobile = self.mobile;
        let now = ctx.input(|i| i.time);
        // The analysis: collect the result, and once every step has had its
        // moment, show it.
        if let Some(Organize::Thinking { opts, since, rx, result }) = &mut self.organize {
            if *since < 0.0 {
                *since = now;
            }
            if result.is_none() {
                if let Ok(r) = rx.try_recv() {
                    *result = Some(r);
                }
            }
            let shown = steps(opts).len() - 1;
            if result.is_some() && now - *since >= STEP_S * shown as f64 {
                let opts = opts.clone();
                let r = result.take().unwrap_or_default();
                self.organize = Some(if r.is_empty() {
                    Organize::Nothing(opts)
                } else {
                    let keep = vec![true; r.len()];
                    Organize::Review { opts, suggestions: r, keep }
                });
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
        let Some(stage) = &mut self.organize else { return };
        let mut dismiss = backdrop(ctx, "organize-backdrop");
        dismiss |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let mut apply = false;
        let mut start: Option<Options> = None;
        let mut back: Option<Options> = None;
        let names: HashMap<String, String> = self.data.pdfs.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
        let topic_colors: HashMap<String, String> = self.data.topics.iter().map(|t| (t.id.clone(), t.color.clone())).collect();
        let n_docs = self.data.pdfs.iter().filter(|p| p.exists).count();
        let n_unsorted = self.data.pdfs.iter().filter(|p| p.exists && p.topic_ids.is_empty()).count();
        let bh = if mobile { 46.0 } else { 30.0 };
        dialog(ctx, &pal, "organize", |ui| match stage {
            Organize::Survey(o) => {
                if !mobile {
                    ui.set_width(480.0);
                }
                dialog_header(ui, &pal, Icon::Organize, pal.accent, tr("Organize by topic"), Some(tr("Choose how to group. Nothing changes until you confirm.")));
                let max_h = (ui.ctx().screen_rect().height() * 0.62).clamp(200.0, 560.0);
                egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    survey_heading(ui, &pal, tr("Make topics from"));
                    if settings::toggle(ui, &pal, tr("Subject"), Some(tr("From titles, keywords, chapters and first pages")), o.subject) {
                        o.subject = !o.subject;
                    }
                    if settings::toggle(ui, &pal, tr("Author"), Some(tr("Authors with several documents")), o.author) {
                        o.author = !o.author;
                    }
                    if settings::toggle(ui, &pal, tr("Document type"), Some(tr("Books, papers, slides, invoices and receipts")), o.kind) {
                        o.kind = !o.kind;
                    }
                    if settings::toggle(ui, &pal, tr("Language"), Some(tr("Only when your library mixes languages")), o.language) {
                        o.language = !o.language;
                    }
                    if settings::toggle(ui, &pal, tr("Decade"), Some(tr("From copyright lines and file dates")), o.decade) {
                        o.decade = !o.decade;
                    }
                    if settings::toggle(ui, &pal, tr("Publisher"), Some(tr("Read from the first pages")), o.publisher) {
                        o.publisher = !o.publisher;
                    }
                    if settings::toggle(ui, &pal, tr("Series"), Some(tr("Multi-volume works and book series")), o.series) {
                        o.series = !o.series;
                    }
                    if o.subject {
                        survey_heading(ui, &pal, tr("How detailed"));
                        let cur = [Detail::Broad, Detail::Balanced, Detail::Detailed].iter().position(|d| *d == o.detail);
                        if let Some(i) = settings::choice(ui, &pal, tr("Topics"), None, &[tr("Broad fields"), tr("Balanced"), tr("Specific subjects")], cur) {
                            o.detail = [Detail::Broad, Detail::Balanced, Detail::Detailed][i];
                        }
                        if settings::toggle(ui, &pal, tr("Place the rest by likeness"), Some(tr("Unplaced documents join the most similar topic")), o.gather) {
                            o.gather = !o.gather;
                        }
                    }
                    survey_heading(ui, &pal, tr("Arrangement"));
                    if settings::toggle(ui, &pal, tr("Nest topics"), Some(tr("Subjects inside fields; other groups in their own topic")), o.nest) {
                        o.nest = !o.nest;
                    }
                    let mins = [2usize, 3, 5];
                    if let Some(i) = settings::choice(ui, &pal, tr("Smallest topic"), None, &[tr("2 documents"), tr("3 documents"), tr("5 documents")], mins.iter().position(|m| *m == o.min_docs)) {
                        o.min_docs = mins[i];
                    }
                    let unsorted_label = trf!("Only unsorted ({n})", n = n_unsorted);
                    let all_label = trf!("All documents ({n})", n = n_docs);
                    if let Some(i) = settings::choice(ui, &pal, tr("Which documents"), None, &[all_label.as_str(), unsorted_label.as_str()], Some(o.only_unsorted as usize)) {
                        o.only_unsorted = i == 1;
                    }
                });
                let ready = o.any() && (if o.only_unsorted { n_unsorted } else { n_docs }) >= 2;
                let (ok, cancel) = dialog_buttons(ui, &pal, tr("Start"), ready, false);
                if ok {
                    start = Some(o.clone());
                }
                dismiss |= cancel;
            }
            Organize::Reading { opts, want, got, last } => {
                let list = steps(opts);
                dialog_header(ui, &pal, Icon::Organize, pal.accent, tr("Organizing your library"), Some(tr("Nothing changes until you review.")));
                let detail = if last.is_empty() { trf!("{n} of {total}", n = got.len(), total = want.len()) } else { trf!("{n} of {total} · {name}", n = got.len(), total = want.len(), name = one_line(last)) };
                steps_list(ui, &pal, &list, 0, Some((got.len() as f32 / want.len().max(1) as f32, detail)));
                dismiss |= cancel_row(ui, &pal, bh);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
            Organize::Thinking { opts, since, .. } => {
                let list = steps(opts);
                let at = 1 + (((now - since.max(0.0)) / STEP_S) as usize).min(list.len() - 2);
                dialog_header(ui, &pal, Icon::Organize, pal.accent, tr("Organizing your library"), Some(tr("Nothing changes until you review.")));
                steps_list(ui, &pal, &list, at, None);
                dismiss |= cancel_row(ui, &pal, bh);
            }
            Organize::Nothing(opts) => {
                dialog_header(ui, &pal, Icon::Info, pal.txt_dim, tr("No shared topics found"), Some(tr("Try other choices or a smaller minimum.")));
                let (ok, cancel) = dialog_buttons(ui, &pal, tr("Change choices"), true, false);
                if ok {
                    back = Some(opts.clone());
                }
                dismiss |= cancel;
            }
            Organize::Review { opts, suggestions, keep } => {
                if !mobile {
                    ui.set_width(480.0);
                }
                dialog_header(ui, &pal, Icon::Organize, pal.accent, tr("Suggested topics"), Some(tr("Untick what you don't want. You can undo it later.")));
                let max_h = (ui.ctx().screen_rect().height() * 0.55).clamp(160.0, 460.0);
                egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for i in 0..suggestions.len() {
                        let s = &suggestions[i];
                        let mut depth = 0;
                        let mut p = s.parent;
                        while let Some(q) = p {
                            depth += 1;
                            p = suggestions[q].parent;
                        }
                        let inside = suggestions.iter().filter(|x| x.parent == Some(i)).count();
                        let tint = s.existing.as_ref().and_then(|id| topic_colors.get(id)).map_or(pal.accent, |c| parse_hex(c));
                        if suggestion_row(ui, &pal, s, keep[i], tint, &names, mobile, depth, inside).clicked() {
                            keep[i] = !keep[i];
                        }
                    }
                });
                let any = keep.iter().any(|k| *k);
                ui.add_space(6.0);
                let l = ui.add(egui::Label::new(egui::RichText::new(tr("Change choices")).color(pal.txt_dim).size(12.5).underline()).sense(Sense::click()));
                if l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    back = Some(opts.clone());
                }
                let (ok, cancel) = dialog_buttons(ui, &pal, tr("Organize"), any, false);
                apply |= ok;
                dismiss |= cancel;
            }
        });
        if let Some(o) = start {
            self.begin_organize(o);
        } else if let Some(o) = back {
            self.organize = Some(Organize::Survey(o));
        } else if apply {
            self.apply_organize(ctx);
        } else if dismiss {
            self.organize = None;
        }
    }

    /// The sidebar's Topics section: the header with its buttons, the topic
    /// tree, dragging a topic into another or beside one, and each topic's
    /// menu.
    pub(super) fn ui_sidebar_topics(&mut self, ui: &mut egui::Ui) {
        let pal = self.pal;
        // Header: sort by name, and fold or unfold every subtopic list.
        let branches: Vec<String> = self.data.topics.iter().filter(|t| self.data.topics.iter().any(|c| c.parent.as_deref() == Some(&t.id) || c.also.contains(&t.id))).map(|t| t.id.clone()).collect();
        let any_folded = branches.iter().any(|id| self.data.topic(id).is_some_and(|t| t.folded));
        let mut extras: Vec<(Icon, bool, &str)> = vec![(Icon::SortAz, self.data.topics_az, if self.data.topics_az { tr("Sorted by name. Click to use your own order") } else { tr("Sort by name") })];
        if !branches.is_empty() {
            extras.push(if any_folded { (Icon::ExpandAll, false, tr("Unfold all")) } else { (Icon::CollapseAll, false, tr("Fold all")) });
        }
        let (toggle, add, extra) = self.section_header(ui, tr("TOPICS"), self.show_topics, &extras);
        if toggle {
            self.show_topics = !self.show_topics;
        }
        if add {
            self.start_new_topic(None);
        }
        match extra {
            Some(0) => {
                self.data.topics_az = !self.data.topics_az;
                self.save();
            }
            Some(_) => {
                for t in self.data.topics.iter_mut().filter(|t| branches.contains(&t.id)) {
                    t.folded = !any_folded;
                }
                self.save();
            }
            None => {}
        }
        if !self.show_topics {
            self.drag_topic = None;
            return;
        }

        // A long list can be narrowed: a topic shows when its name matches,
        // with the topics it sits in, folded or not.
        if self.data.topics.len() > TOPIC_FILTER_FROM || !self.topic_query.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                icon::draw(ui.painter(), Icon::Search, r, pal.txt_dim.gamma_multiply(0.8));
                let clear_w = if self.topic_query.is_empty() { 0.0 } else { 24.0 };
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.topic_query)
                        .desired_width((ui.available_width() - clear_w - 6.0).max(40.0))
                        .hint_text(egui::RichText::new(tr("Find a topic")).color(pal.txt_dim.gamma_multiply(0.55)))
                        .frame(false),
                );
                if field.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.topic_query.clear();
                }
                if !self.topic_query.is_empty() && icon::button(ui, Icon::Close, 20.0, pal.txt_dim, pal.card_hov).on_hover_text(tr("Clear")).clicked() {
                    self.topic_query.clear();
                }
            });
            ui.add_space(2.0);
        }
        let query = self.topic_query.trim().to_lowercase();
        let shown: Option<HashSet<String>> = (!query.is_empty()).then(|| {
            let mut keep = HashSet::new();
            for t in self.data.topics.iter().filter(|t| t.name.to_lowercase().contains(&query)) {
                let mut cur = Some(t.id.clone());
                while let Some(c) = cur {
                    if !keep.insert(c.clone()) {
                        break;
                    }
                    cur = self.data.topic(&c).and_then(|t| t.parent.clone());
                }
            }
            keep
        });

        let (now, link_key) = ui.input(|i| (i.time, i.modifiers.command || i.modifiers.alt));
        let tree = match &shown {
            Some(keep) => self.data.topic_tree_links(false).into_iter().filter(|r| keep.contains(&r.id) && r.link_in.is_none()).collect(),
            None => self.data.topic_tree_links(true),
        };
        if shown.as_ref().is_some_and(|k| k.is_empty()) {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(tr("No topic by that name")).color(pal.txt_dim).size(11.5));
            });
        }
        let is_tree = !branches.is_empty();
        let counts = self.topic_counts();
        // Where the dragged topic would go, as worked out last frame.
        let plan = self.drag_topic.as_ref().and_then(|d| d.plan(now, link_key));
        let dragging = self.drag_topic.as_ref().map(|d| d.id.clone());
        let mut rows: Vec<DropRow> = Vec::new();
        let mut action: Option<(String, TopicAction)> = None;
        for row in &tree {
            let Some(t) = self.data.topic(&row.id).cloned() else { continue };
            let n = counts.get(&t.id).copied().unwrap_or(0);
            let active = matches!(&self.filter, Filter::Topic(id) if id == &t.id);
            // A cross reference: the same topic, shown here as well. It
            // can't be dragged or dropped on; its menu can take it away.
            if let Some(host) = row.link_in.clone() {
                let resp = self.sidebar_row(ui, &t.name, Icon::Link, parse_hex(&t.color), n, active, Filter::Topic(t.id.clone()), false, RowTree::Leaf(row.depth));
                let home = t.parent.as_deref().map(|p| self.data.topic_path(p));
                let tip = match &home {
                    Some(h) => trf!("Also shown here. It lives in “{home}”.", home = h),
                    None => tr("Also shown here. It lives at the top level.").to_string(),
                };
                let resp = resp.on_hover_text(tip);
                resp.context_menu(|ui| {
                    if let Some(a) = self.link_menu(ui, &t, &host) {
                        action = Some((t.id.clone(), a));
                        ui.close_menu();
                    }
                });
                continue;
            }
            let shape = match (is_tree, row.has_children) {
                (false, _) => RowTree::Flat,
                (true, false) => RowTree::Leaf(row.depth),
                (true, true) => RowTree::Branch(row.depth, t.folded),
            };
            let resp = self.sidebar_row(ui, &t.name, Icon::Folder, parse_hex(&t.color), n, active, Filter::Topic(t.id.clone()), true, shape);
            let open_branch = row.has_children && !t.folded;
            rows.push(DropRow { id: t.id.clone(), rect: resp.rect, depth: row.depth, open_branch, ghost: false });
            let p = ui.painter();
            if dragging.as_deref() == Some(t.id.as_str()) {
                // The topic being moved: faded, with a dashed outline.
                p.rect_filled(resp.rect, CornerRadius::same(6), pal.panel.gamma_multiply(0.6));
                dashed_rect(p, resp.rect.shrink(0.5), Stroke::new(1.0_f32, pal.txt_dim.gamma_multiply(0.7)));
            }
            if let Some(pl) = plan.as_ref().filter(|pl| pl.target == t.id) {
                let indent = resp.rect.left() + if is_tree { row.depth.min(6) as f32 * 14.0 + 16.0 } else { 0.0 };
                match pl.zone {
                    Zone::Into if pl.ready => {
                        p.rect_filled(resp.rect, CornerRadius::same(6), pal.accent.gamma_multiply(if pl.link { 0.06 } else { 0.12 }));
                        p.rect_stroke(resp.rect, CornerRadius::same(6), Stroke::new(1.5_f32, pal.accent), egui::StrokeKind::Inside);
                    }
                    Zone::Into => {
                        // Resting on a topic: a bar fills while Folio waits,
                        // so a topic is never put inside another by passing over it.
                        let f = pl.progress;
                        p.rect_stroke(resp.rect, CornerRadius::same(6), Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.5)), egui::StrokeKind::Inside);
                        let bar = Rect::from_min_size(Pos2::new(resp.rect.left() + 4.0, resp.rect.bottom() - 3.0), Vec2::new((resp.rect.width() - 8.0) * f, 2.0));
                        p.rect_filled(bar, CornerRadius::same(1), pal.accent);
                        ui.ctx().request_repaint();
                    }
                    Zone::Before | Zone::After => {
                        let y = if pl.zone == Zone::Before { resp.rect.top() } else { resp.rect.bottom() };
                        p.circle_stroke(Pos2::new(indent + 4.0, y), 3.0, Stroke::new(1.5_f32, pal.accent));
                        p.line_segment([Pos2::new(indent + 7.0, y), Pos2::new(resp.rect.right() - 4.0, y)], Stroke::new(2.0_f32, pal.accent));
                    }
                }
                // Inside: show the topic in its new place, under the target,
                // before anything is moved.
                if pl.zone == Zone::Into && pl.ready {
                    if let Some(moving) = dragging.as_deref().and_then(|id| self.data.topic(id)).cloned() {
                        let (gr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
                        let left = gr.left() + if is_tree { (row.depth + 1).min(6) as f32 * 14.0 + 16.0 } else { 18.0 };
                        let p = ui.painter();
                        let body = Rect::from_min_max(Pos2::new(left - 2.0, gr.top() + 2.0), Pos2::new(gr.right(), gr.bottom() - 2.0));
                        p.rect_filled(body, CornerRadius::same(6), pal.accent.gamma_multiply(0.07));
                        dashed_rect(p, body, Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.8)));
                        icon::draw(p, if pl.link { Icon::Link } else { Icon::Folder }, Rect::from_center_size(Pos2::new(left + 15.0, gr.center().y), Vec2::splat(16.0)), parse_hex(&moving.color));
                        let font = egui::FontId::proportional(13.0);
                        // A cross reference says so: the topic stays where it is.
                        let tag = if pl.link { tr("also here") } else { "" };
                        let small = egui::FontId::proportional(10.5);
                        let tag_w = if tag.is_empty() { 0.0 } else { p.layout_no_wrap(tag.to_string(), small.clone(), pal.accent).size().x + 10.0 };
                        let text = fit_text(p, &moving.name, &font, (body.right() - left - 40.0 - tag_w).max(20.0));
                        let g = p.layout_no_wrap(text, font, pal.txt);
                        let name_w = g.size().x;
                        p.galley(Pos2::new(left + 30.0, gr.center().y - g.size().y / 2.0), g, pal.txt);
                        if !tag.is_empty() {
                            p.text(Pos2::new(left + 30.0 + name_w + 8.0, gr.center().y), egui::Align2::LEFT_CENTER, tag, small, pal.accent);
                        }
                        rows.push(DropRow { id: t.id.clone(), rect: gr, depth: row.depth + 1, open_branch: false, ghost: true });
                    }
                }
            }
            if resp.drag_started() {
                self.drag_topic = Some(TopicDrag { id: t.id.clone(), hover: None });
            }
            // Right-click: the topic's menu.
            resp.context_menu(|ui| {
                if let Some(a) = self.topic_menu(ui, &t) {
                    action = Some((t.id.clone(), a));
                    ui.close_menu();
                }
            });
        }
        if tree.is_empty() {
            ui.label(egui::RichText::new(tr("No topics yet")).color(pal.txt_dim).size(11.0));
        }

        // Dragging: work out where the topic would go, and on release put it
        // there. Escape or letting go anywhere else leaves it where it was.
        if let Some(d) = self.drag_topic.as_mut() {
            let (pointer, released, esc) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.any_released(), i.key_pressed(egui::Key::Escape)));
            // Only rows in view take a drop. Held near the list's top or
            // bottom, the list scrolls.
            let view = ui.clip_rect();
            if let Some(p) = pointer.filter(|p| view.x_range().contains(p.x)) {
                let edge = 28.0;
                let up = (view.top() + edge - p.y).clamp(0.0, edge);
                let down = (p.y - view.bottom() + edge).clamp(0.0, edge);
                let dt = ui.input(|i| i.stable_dt).min(0.05);
                if up > 0.0 || down > 0.0 {
                    ui.scroll_with_delta_animation(Vec2::new(0.0, (up - down) * 16.0 * dt), egui::style::ScrollAnimation::none());
                }
            }
            let blocked = self.data.topic_home_subtree(&d.id);
            let parent = self.data.topic(&d.id).and_then(|t| t.parent.clone());
            let az = self.data.topics_az;
            let found = pointer.filter(|p| view.contains(*p)).and_then(|p| rows.iter().find(|r| r.rect.contains(p)).map(|r| (r, p)));
            let next = found.and_then(|(r, p)| {
                if blocked.contains(&r.id) {
                    return None;
                }
                let zone = if r.ghost {
                    Zone::Into
                } else {
                    let f = (p.y - r.rect.top()) / r.rect.height().max(1.0);
                    if f < 0.28 && !az {
                        Zone::Before
                    } else if f > 0.72 && !az && !r.open_branch {
                        Zone::After
                    } else {
                        Zone::Into
                    }
                };
                // Already inside it: nothing to do.
                if zone == Zone::Into && parent.as_deref() == Some(r.id.as_str()) {
                    return None;
                }
                Some((r.id.clone(), zone))
            });
            let over_blocked = found.is_some_and(|(r, _)| blocked.contains(&r.id) && r.id != d.id);
            d.hover = match (next, d.hover.take()) {
                (Some((id, z)), Some((oid, oz, since))) if id == oid && z == oz => Some((id, z, since)),
                (Some((id, z)), _) => Some((id, z, now)),
                (None, _) => None,
            };
            ui.ctx().set_cursor_icon(if over_blocked { egui::CursorIcon::NotAllowed } else { egui::CursorIcon::Grabbing });
            // The topic follows the pointer, with what letting go would do.
            if let Some(p) = pointer {
                if let Some(t) = self.data.topic(&d.id) {
                    let into = plan.as_ref().filter(|pl| pl.zone == Zone::Into && pl.ready);
                    let link = into.is_some_and(|pl| pl.link);
                    let hint = match into {
                        Some(pl) if pl.link => trf!("Also show in “{target}”", target = self.data.topic(&pl.target).map(|x| one_line(&x.name)).unwrap_or_default()),
                        Some(_) => tr("Hold Ctrl to show it in both places").to_string(),
                        None => String::new(),
                    };
                    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("topic-drag")));
                    let font = egui::FontId::proportional(12.5);
                    let small = egui::FontId::proportional(10.5);
                    let text = fit_text(&painter, &t.name, &font, 180.0);
                    let g = painter.layout_no_wrap(text, font, pal.txt);
                    let hint = fit_text(&painter, &hint, &small, 220.0);
                    let hg = painter.layout_no_wrap(hint, small, if link { pal.accent } else { pal.txt_dim });
                    let w = (g.size().x + 34.0).max(if hg.size().x > 0.0 { hg.size().x + 18.0 } else { 0.0 });
                    let h = if hg.size().x > 0.0 { 40.0 } else { 24.0 };
                    let r = Rect::from_min_size(p + Vec2::new(14.0, 10.0), Vec2::new(w, h));
                    painter.rect(r, CornerRadius::same(6), pal.card, Stroke::new(1.0_f32, if link { pal.accent } else { pal.border }), egui::StrokeKind::Inside);
                    let top = Pos2::new(r.left(), r.top() + 12.0);
                    icon::draw(&painter, if link { Icon::Link } else { Icon::Folder }, Rect::from_center_size(Pos2::new(r.left() + 13.0, top.y), Vec2::splat(14.0)), parse_hex(&t.color));
                    painter.galley(Pos2::new(r.left() + 25.0, top.y - g.size().y / 2.0), g, pal.txt);
                    if hg.size().x > 0.0 {
                        painter.galley(Pos2::new(r.left() + 9.0, r.top() + 22.0), hg, pal.txt_dim);
                    }
                }
            }
            ui.ctx().request_repaint();
            if esc {
                self.drag_topic = None;
            } else if released {
                let plan = self.drag_topic.take().and_then(|d| d.plan(now, link_key).filter(|p| p.ready).map(|p| (d.id, p)));
                if let Some((id, pl)) = plan {
                    self.drop_topic(ui.ctx(), &id, &pl);
                }
            }
        }

        if let Some((id, a)) = action {
            match a {
                TopicAction::Open => self.filter = Filter::Topic(id),
                TopicAction::NewSub => self.start_new_topic(Some(id)),
                TopicAction::Rename => self.start_topic_rename(&id),
                TopicAction::Delete => self.confirm_delete_topic = Some(id),
                TopicAction::Colour(c) => {
                    if let Some(t) = self.data.topics.iter_mut().find(|t| t.id == id) {
                        t.color = c;
                    }
                    self.save();
                }
                TopicAction::Move(dest) => self.move_topic(&id, dest),
                TopicAction::Also(other, on) => self.set_also(ui.ctx(), &id, &other, on),
                TopicAction::Home => {
                    // Open the way to where it lives, and show it.
                    let mut cur = self.data.topic(&id).and_then(|t| t.parent.clone());
                    while let Some(c) = cur {
                        cur = self.data.topic(&c).and_then(|t| t.parent.clone());
                        if let Some(t) = self.data.topics.iter_mut().find(|t| t.id == c) {
                            t.folded = false;
                        }
                    }
                    self.filter = Filter::Topic(id);
                    self.save();
                }
            }
        }
        if self.data.pdfs.len() >= 2 && self.organize.is_none() {
            ui.add_space(2.0);
            if self.sidebar_action(ui, Icon::Organize, tr("Organize by topic…")).clicked() {
                self.start_organize();
            }
        }
    }

    /// Put a dragged topic where the plan says: inside a topic (as its last
    /// subtopic), or just before or after one, at its level.
    fn drop_topic(&mut self, ctx: &egui::Context, id: &str, pl: &DropPlan) {
        if pl.link {
            self.set_also(ctx, id, &pl.target, true);
            return;
        }
        let Some(target) = self.data.topic(&pl.target).cloned() else { return };
        let Some(from) = self.data.topics.iter().position(|t| t.id == id) else { return };
        let mut item = self.data.topics.remove(from);
        match pl.zone {
            Zone::Into => {
                item.parent = Some(target.id.clone());
                let name = item.name.clone();
                self.data.topics.push(item);
                if let Some(t) = self.data.topics.iter_mut().find(|t| t.id == target.id) {
                    t.folded = false;
                }
                self.toast(ctx, &trf!("“{name}” is now inside “{target}”", name = one_line(&name), target = one_line(&target.name)));
            }
            Zone::Before | Zone::After => {
                item.parent = target.parent.clone();
                let at = self.data.topics.iter().position(|t| t.id == target.id).map_or(self.data.topics.len(), |i| if pl.zone == Zone::After { i + 1 } else { i });
                self.data.topics.insert(at, item);
            }
        }
        self.data.mend_topic_tree();
        self.save();
    }

    /// Show topic `id` inside `other` as well (or stop), and say so.
    pub(super) fn set_also(&mut self, ctx: &egui::Context, id: &str, other: &str, on: bool) {
        let (Some(name), Some(target)) = (self.data.topic(id).map(|t| one_line(&t.name)), self.data.topic(other).map(|t| one_line(&t.name))) else { return };
        if !self.data.set_also(id, other, on) {
            self.toast(ctx, &trf!("“{name}” can't also be inside “{target}”", name = name, target = target));
            return;
        }
        if on {
            if let Some(t) = self.data.topics.iter_mut().find(|t| t.id == other) {
                t.folded = false;
            }
            self.toast(ctx, &trf!("“{name}” is also in “{target}” now", name = name, target = target));
        } else {
            self.toast(ctx, &trf!("“{name}” is no longer shown in “{target}”", name = name, target = target));
        }
        self.save();
    }

    /// The menu of a cross reference: the topic, shown inside `host` too.
    fn link_menu(&self, ui: &mut egui::Ui, t: &Topic, host: &str) -> Option<TopicAction> {
        let pal = self.pal;
        ui.set_min_width(240.0);
        ui.set_max_width(280.0);
        let mut picked = None;
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
        let p = ui.painter();
        icon::draw(p, Icon::Link, Rect::from_center_size(Pos2::new(r.left() + 17.0, r.center().y), Vec2::splat(16.0)), parse_hex(&t.color));
        let font = egui::FontId::proportional(13.5);
        p.text(Pos2::new(r.left() + 36.0, r.center().y), egui::Align2::LEFT_CENTER, fit_text(p, &t.name, &font, r.width() - 44.0), font, pal.txt);
        menu_rule(ui, &pal);
        if menu_item(ui, &pal, Icon::Library, tr("Show documents"), None).clicked() {
            picked = Some(TopicAction::Open);
        }
        if menu_item(ui, &pal, Icon::Folder, tr("Go to where it lives"), None).clicked() {
            picked = Some(TopicAction::Home);
        }
        menu_rule(ui, &pal);
        let host_name = self.data.topic(host).map(|h| one_line(&h.name)).unwrap_or_default();
        if menu_item(ui, &pal, Icon::Close, &trf!("Remove from “{host}”", host = host_name), None).on_hover_text(tr("Only this reference goes. The topic and its documents stay.")).clicked() {
            picked = Some(TopicAction::Also(host.to_string(), false));
        }
        picked
    }

    /// A topic's right-click menu, drawn like the documents' menus. Returns
    /// what was picked.
    fn topic_menu(&self, ui: &mut egui::Ui, t: &Topic) -> Option<TopicAction> {
        let pal = self.pal;
        ui.set_min_width(240.0);
        ui.set_max_width(280.0);
        let mut picked = None;
        // The topic's name (and where it sits) heads the menu.
        let path = self.data.topic_path(&t.id);
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
        let p = ui.painter();
        icon::draw(p, Icon::Folder, Rect::from_center_size(Pos2::new(r.left() + 17.0, r.center().y), Vec2::splat(16.0)), parse_hex(&t.color));
        let font = egui::FontId::proportional(13.5);
        p.text(Pos2::new(r.left() + 36.0, r.center().y), egui::Align2::LEFT_CENTER, fit_text(p, &path, &font, r.width() - 44.0), font, pal.txt);
        menu_rule(ui, &pal);
        if menu_item(ui, &pal, Icon::Library, tr("Show documents"), None).clicked() {
            picked = Some(TopicAction::Open);
        }
        if menu_item_tinted(ui, &pal, Icon::Plus, tr("New subtopic…"), None, Some(pal.accent)).clicked() {
            picked = Some(TopicAction::NewSub);
        }
        if menu_item(ui, &pal, Icon::Rename, tr("Rename"), None).clicked() {
            picked = Some(TopicAction::Rename);
        }
        // "Move into" opens a list of where it can go, in the menu itself.
        let open_id = egui::Id::new(("topic-move-open", &t.id));
        let open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
        let resp = menu_item(ui, &pal, if open { Icon::Chevron } else { Icon::ChevronRight }, tr("Move into"), None);
        if resp.clicked() {
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
        if open {
            egui::ScrollArea::vertical().id_salt(("topic-move", &t.id)).max_height(220.0).show(ui, |ui| {
                ui.add_space(2.0);
                if let Some(dest) = move_menu(ui, &pal, &self.data, t) {
                    picked = Some(TopicAction::Move(dest));
                }
            });
            let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
            let small = egui::FontId::proportional(11.0);
            let hint = tr("Or drag it onto a topic and hold.");
            ui.painter().text(Pos2::new(hr.left() + 12.0, hr.center().y), egui::Align2::LEFT_CENTER, fit_text(ui.painter(), hint, &small, hr.width() - 20.0), small, pal.txt_dim);
        }
        // "Also show in": the same topic inside other topics, no copies.
        let also_id = egui::Id::new(("topic-also-open", &t.id));
        let also_open = ui.data(|d| d.get_temp::<bool>(also_id).unwrap_or(false));
        let n_also = t.also.len();
        let count = (n_also > 0).then(|| n_also.to_string());
        let resp = menu_item(ui, &pal, if also_open { Icon::Chevron } else { Icon::Link }, tr("Also show in"), count.as_deref());
        if resp.clicked() {
            ui.data_mut(|d| d.insert_temp(also_id, !also_open));
        }
        if also_open {
            egui::ScrollArea::vertical().id_salt(("topic-also", &t.id)).max_height(220.0).show(ui, |ui| {
                ui.add_space(2.0);
                if let Some((other, on)) = also_menu(ui, &pal, &self.data, t) {
                    picked = Some(TopicAction::Also(other, on));
                }
            });
            let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::hover());
            let small = egui::FontId::proportional(11.0);
            let hint = tr("Or hold Ctrl while dropping it on a topic.");
            ui.painter().text(Pos2::new(hr.left() + 12.0, hr.center().y), egui::Align2::LEFT_CENTER, fit_text(ui.painter(), hint, &small, hr.width() - 20.0), small, pal.txt_dim);
        }
        menu_rule(ui, &pal);
        menu_heading(ui, &pal, tr("Colour"));
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            for c in accent::topic_colors(&pal) {
                let (r, cr) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                let col = parse_hex(c);
                ui.painter().circle_filled(r.center(), if cr.hovered() { 8.0 } else { 7.0 }, col);
                if &t.color == c {
                    ui.painter().circle_stroke(r.center(), 9.5, Stroke::new(1.5_f32, pal.txt));
                }
                if cr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    picked = Some(TopicAction::Colour(c.to_string()));
                }
            }
        });
        ui.add_space(4.0);
        menu_rule(ui, &pal);
        if menu_item_tinted(ui, &pal, Icon::Trash, tr("Delete topic"), None, Some(DANGER)).clicked() {
            picked = Some(TopicAction::Delete);
        }
        picked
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

/// A small heading inside the survey.
fn survey_heading(ui: &mut egui::Ui, pal: &Pal, label: &str) {
    ui.add_space(10.0);
    ui.label(egui::RichText::new(label.to_uppercase()).color(pal.txt_dim).size(11.0).strong());
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::ZERO, pal.border);
    ui.add_space(2.0);
}

/// The analysis as a list of steps: done ones ticked, the current one
/// turning, later ones dim. The current step may carry a progress bar.
fn steps_list(ui: &mut egui::Ui, pal: &Pal, steps: &[&str], current: usize, progress: Option<(f32, String)>) {
    ui.add_space(4.0);
    for (i, label) in steps.iter().enumerate() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
        let c = Pos2::new(rect.left() + 10.0, rect.center().y);
        let p = ui.painter();
        let color = if i < current {
            icon::draw(p, Icon::Success, Rect::from_center_size(c, Vec2::splat(16.0)), pal.accent);
            pal.txt_dim
        } else if i == current {
            // A turning arc.
            let t = ui.input(|inp| inp.time) as f32 * 5.0;
            let pts: Vec<Pos2> = (0..=20).map(|k| t + k as f32 * 0.22).map(|a| c + Vec2::new(a.cos(), a.sin()) * 6.0).collect();
            p.circle_stroke(c, 6.0, Stroke::new(1.5_f32, pal.border));
            p.add(egui::Shape::line(pts, Stroke::new(1.8_f32, pal.accent)));
            ui.ctx().request_repaint();
            pal.txt
        } else {
            p.circle_stroke(c, 5.5, Stroke::new(1.2_f32, pal.txt_dim.gamma_multiply(0.45)));
            pal.txt_dim.gamma_multiply(0.6)
        };
        let font = egui::FontId::proportional(13.5);
        let text = fit_text(p, label, &font, rect.width() - 30.0);
        p.text(Pos2::new(rect.left() + 26.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font, color);
        if i == current {
            if let Some((f, detail)) = &progress {
                let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0), Sense::hover());
                let bar = Rect::from_min_max(Pos2::new(bar.left() + 26.0, bar.center().y - 2.0), Pos2::new(bar.right(), bar.center().y + 2.0));
                ui.painter().rect_filled(bar, CornerRadius::same(2), pal.border);
                ui.painter().rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * f.clamp(0.03, 1.0), bar.height())), CornerRadius::same(2), pal.accent);
                let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.0), Sense::hover());
                let small = egui::FontId::proportional(11.5);
                let text = fit_text(ui.painter(), detail, &small, line.width() - 26.0);
                ui.painter().text(Pos2::new(line.left() + 26.0, line.center().y), egui::Align2::LEFT_CENTER, text, small, pal.txt_dim);
            }
        }
    }
}

/// A right-aligned Cancel. Returns true when pressed.
fn cancel_row(ui: &mut egui::Ui, pal: &Pal, h: f32) -> bool {
    ui.add_space(14.0);
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), h + 2.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let b = egui::Button::new(egui::RichText::new(tr("Cancel")).color(pal.txt)).min_size(Vec2::new(84.0, h)).corner_radius(CornerRadius::same(7));
        ui.add(b).clicked()
    })
    .inner
}

/// One suggested topic: a tick box, its name (stepped in under its parent),
/// what it groups by and how many documents, and the first few of them.
#[allow(clippy::too_many_arguments)]
fn suggestion_row(ui: &mut egui::Ui, pal: &Pal, s: &Suggestion, on: bool, tint: Color32, names: &HashMap<String, String>, mobile: bool, depth: usize, inside: usize) -> egui::Response {
    let h = if mobile { 60.0 } else { 50.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    let p = ui.painter();
    if resp.hovered() || resp.is_pointer_button_down_on() {
        p.rect_filled(rect, CornerRadius::same(8), pal.card_hov);
    }
    let left = rect.left() + depth.min(4) as f32 * 22.0;
    if depth > 0 {
        // A hairline elbow from the parent.
        let x = left - 10.0;
        p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.center().y)], Stroke::new(1.0_f32, pal.border));
        p.line_segment([Pos2::new(x, rect.center().y), Pos2::new(x + 6.0, rect.center().y)], Stroke::new(1.0_f32, pal.border));
    }
    // The tick box, with a drawn check (the font has no ✓).
    let bx = Rect::from_center_size(Pos2::new(left + 18.0, rect.center().y), Vec2::splat(18.0));
    if on {
        p.rect_filled(bx, CornerRadius::same(4), pal.accent);
        let pts = [bx.left_center() + Vec2::new(4.0, 0.5), Pos2::new(bx.left() + 7.5, bx.bottom() - 5.0), Pos2::new(bx.right() - 4.0, bx.top() + 5.0)];
        p.line_segment([pts[0], pts[1]], Stroke::new(2.0_f32, pal.on_accent));
        p.line_segment([pts[1], pts[2]], Stroke::new(2.0_f32, pal.on_accent));
    } else {
        p.rect_stroke(bx, CornerRadius::same(4), Stroke::new(1.5_f32, pal.txt_dim), egui::StrokeKind::Inside);
    }
    let ir = Rect::from_center_size(Pos2::new(left + 46.0, rect.top() + h * 0.34), Vec2::splat(16.0));
    icon::draw(p, Icon::Folder, ir, tint);
    let x = left + 62.0;
    let kind = match s.facet {
        Facet::Field => tr("Field"),
        Facet::Subject => tr("Subject"),
        Facet::Author => tr("Author"),
        Facet::Kind => tr("Type"),
        Facet::Language => tr("Language"),
        Facet::Decade => tr("Decade"),
        Facet::Publisher => tr("Publisher"),
        Facet::Series => tr("Series"),
        Facet::Group => tr("Group"),
    };
    let count = match (s.facet, s.docs.len()) {
        (Facet::Group, _) => match inside {
            1 => tr("1 topic inside").to_string(),
            n => trf!("{n} topics inside", n = n),
        },
        (_, 1) => tr("1 document").to_string(),
        (_, n) => trf!("{n} documents", n = n),
    };
    let count = if s.existing.is_some() { format!("{kind} · {count} · {}", tr("existing")) } else { format!("{kind} · {count}") };
    let small = egui::FontId::proportional(11.5);
    let count_w = p.layout_no_wrap(count.clone(), small.clone(), pal.txt_dim).size().x.min((rect.right() - x) * 0.55);
    let count_shown = fit_text(p, &count, &small, count_w);
    p.text(Pos2::new(rect.right() - 8.0, ir.center().y), egui::Align2::RIGHT_CENTER, &count_shown, small.clone(), pal.txt_dim);
    let name_font = egui::FontId::proportional(14.0);
    let name_w = (rect.right() - 8.0 - count_w - 12.0 - x).max(20.0);
    let name = fit_text(p, &s.name, &name_font, name_w);
    p.text(Pos2::new(x, ir.center().y), egui::Align2::LEFT_CENTER, name, name_font, if on { pal.txt } else { pal.txt_dim });
    let docs: Vec<String> = s.docs.iter().filter_map(|id| names.get(id)).map(|n| one_line(n)).collect();
    let list = fit_text(p, &docs.join(", "), &small, (rect.right() - 8.0 - x).max(20.0));
    p.text(Pos2::new(x, rect.top() + h * 0.72), egui::Align2::LEFT_CENTER, list, small, pal.txt_dim.gamma_multiply(0.85));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// "Also show in" for a topic: every topic it could also sit inside, as a
/// tree, ticked where it already does. Its home and what is inside it are
/// left out. Returns the one clicked, and whether to show it there.
fn also_menu(ui: &mut egui::Ui, pal: &Pal, data: &crate::model::AppData, t: &Topic) -> Option<(String, bool)> {
    let inside = data.topic_home_subtree(&t.id);
    let mut picked = None;
    let mut any = false;
    for row in data.topic_tree(false) {
        if inside.contains(&row.id) {
            continue;
        }
        let Some(x) = data.topic(&row.id) else { continue };
        // Its home: shown (so the tree reads right) but not a choice.
        if t.parent.as_deref() == Some(row.id.as_str()) {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
            let left = r.left() + 8.0 + row.depth.min(6) as f32 * 14.0;
            let p = ui.painter();
            icon::draw(p, Icon::Folder, Rect::from_center_size(Pos2::new(left + 9.0, r.center().y), Vec2::splat(15.0)), parse_hex(&x.color).gamma_multiply(0.5));
            let small = egui::FontId::proportional(11.0);
            let tag = tr("its home");
            let tag_w = p.layout_no_wrap(tag.to_string(), small.clone(), pal.txt_dim).size().x;
            let font = egui::FontId::proportional(13.0);
            p.text(Pos2::new(left + 26.0, r.center().y), egui::Align2::LEFT_CENTER, fit_text(p, &x.name, &font, (r.right() - left - 40.0 - tag_w).max(20.0)), font, pal.txt_dim);
            p.text(Pos2::new(r.right() - 10.0, r.center().y), egui::Align2::RIGHT_CENTER, tag, small, pal.txt_dim);
            continue;
        }
        any = true;
        let on = t.also.contains(&x.id);
        if super::menu_check_in(ui, pal, Icon::Folder, parse_hex(&x.color), &x.name, on, row.depth).clicked() {
            picked = Some((x.id.clone(), !on));
        }
    }
    if !any {
        ui.label(egui::RichText::new(tr("No other topics yet")).color(pal.txt_dim).size(11.5));
    }
    picked
}
