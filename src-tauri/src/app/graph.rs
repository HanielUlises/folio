//! The topic graph: every topic as a node, joined to the topic it sits inside
//! and to the topics it shares documents with. Documents can be shown too,
//! each joined to its topics. The layout is a small force simulation that
//! settles and then stops. Drag to pan, scroll or pinch to zoom, drag a node
//! to move it, click to see its details, double-click to open it. A library
//! search lights up the matching topics and documents.

use super::*;
use std::hash::{Hash, Hasher};

/// The graph's state between frames: the laid-out nodes, the view and what
/// is selected.
#[derive(Default)]
pub(super) struct GraphView {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    /// What the graph was built from, to rebuild when the library changes.
    sig: u64,
    /// The view: world point (0, 0) sits at the canvas centre plus `pan`.
    pan: Vec2,
    zoom: f32,
    /// How much the simulation still moves things (0 once settled).
    alpha: f32,
    /// The node being dragged, and whether the drag is panning instead.
    drag: Option<usize>,
    /// The selected node's key.
    selected: Option<String>,
    show_docs: bool,
    /// Fit the view to the graph on the next frame.
    want_fit: bool,
    /// The canvas size the view was last fitted to, and whether the user has
    /// moved the view since. An untouched view is fitted again when the
    /// canvas changes size (a window resized, a phone turned).
    fit_size: Vec2,
    moved: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Topic,
    Doc,
}

struct Node {
    /// "t:<id>" for a topic, "d:<id>" for a document.
    key: String,
    id: String,
    kind: Kind,
    label: String,
    color: Color32,
    /// Documents in the topic and its subtopics (a topic's size).
    count: usize,
    pos: Vec2,
    vel: Vec2,
}

#[derive(Clone, Copy, PartialEq)]
enum EdgeKind {
    /// A subtopic and the topic it sits in.
    Parent,
    /// Two topics with this many documents in common.
    Shared(usize),
    /// A document and a topic it is filed in.
    Member,
    /// A topic also shown inside another (a cross reference).
    Also,
}

struct Edge {
    a: usize,
    b: usize,
    kind: EdgeKind,
}

impl Node {
    fn radius(&self) -> f32 {
        match self.kind {
            Kind::Topic => 7.0 + 2.4 * (self.count as f32).sqrt().min(8.0),
            Kind::Doc => 3.5,
        }
    }
}

/// A stable spot for a new node, spread around a circle by index.
fn seed_pos(i: usize, key: &str) -> Vec2 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut h);
    let jitter = (h.finish() % 1000) as f32 / 1000.0;
    let a = i as f32 * 2.399_963 + jitter; // golden angle
    let r = 40.0 + 26.0 * (i as f32).sqrt();
    Vec2::new(a.cos() * r, a.sin() * r)
}

impl GraphView {
    /// Rebuild nodes and edges if the library changed, keeping where
    /// existing nodes were.
    fn sync(&mut self, data: &AppData) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.show_docs.hash(&mut h);
        for t in &data.topics {
            (&t.id, &t.parent, &t.name, &t.color, &t.also).hash(&mut h);
        }
        for p in &data.pdfs {
            (&p.id, &p.topic_ids).hash(&mut h);
            if self.show_docs {
                p.name.hash(&mut h);
            }
        }
        let sig = h.finish();
        if sig == self.sig && (!self.nodes.is_empty() || data.topics.is_empty()) {
            return;
        }
        let first = self.nodes.is_empty();
        self.sig = sig;
        let old: HashMap<String, (Vec2, Vec2)> = self.nodes.drain(..).map(|n| (n.key, (n.pos, n.vel))).collect();
        self.edges.clear();

        let mut index: HashMap<String, usize> = HashMap::new();
        for t in &data.topics {
            let inside = data.topic_subtree(&t.id);
            let count = data.pdfs.iter().filter(|p| p.topic_ids.iter().any(|x| inside.contains(x))).count();
            let key = format!("t:{}", t.id);
            index.insert(t.id.clone(), self.nodes.len());
            self.nodes.push(Node { key, id: t.id.clone(), kind: Kind::Topic, label: t.name.clone(), color: parse_hex(&t.color), count, pos: Vec2::ZERO, vel: Vec2::ZERO });
        }
        for t in &data.topics {
            if let (Some(&a), Some(b)) = (index.get(&t.id), t.parent.as_ref().and_then(|p| index.get(p))) {
                self.edges.push(Edge { a, b: *b, kind: EdgeKind::Parent });
            }
            for other in &t.also {
                if let (Some(&a), Some(&b)) = (index.get(&t.id), index.get(other)) {
                    self.edges.push(Edge { a, b, kind: EdgeKind::Also });
                }
            }
        }
        if self.show_docs {
            for p in &data.pdfs {
                let n = self.nodes.len();
                self.nodes.push(Node { key: format!("d:{}", p.id), id: p.id.clone(), kind: Kind::Doc, label: display_title(&p.name, None), color: Color32::GRAY, count: 0, pos: Vec2::ZERO, vel: Vec2::ZERO });
                for tid in &p.topic_ids {
                    if let Some(&b) = index.get(tid) {
                        self.edges.push(Edge { a: n, b, kind: EdgeKind::Member });
                    }
                }
            }
        } else {
            // Topics that share documents, unless one sits inside the other.
            let n = data.topics.len();
            for i in 0..n {
                for j in i + 1..n {
                    let (a, b) = (&data.topics[i], &data.topics[j]);
                    if a.parent.as_deref() == Some(b.id.as_str()) || b.parent.as_deref() == Some(a.id.as_str()) || a.also.contains(&b.id) || b.also.contains(&a.id) {
                        continue;
                    }
                    let shared = data.pdfs.iter().filter(|p| p.in_topic(&a.id) && p.in_topic(&b.id)).count();
                    if shared > 0 {
                        self.edges.push(Edge { a: i, b: j, kind: EdgeKind::Shared(shared) });
                    }
                }
            }
        }

        // Place nodes: where they were, else next to a neighbour, else on
        // the spiral.
        let mut placed = vec![false; self.nodes.len()];
        for (i, node) in self.nodes.iter_mut().enumerate() {
            if let Some((p, v)) = old.get(&node.key) {
                node.pos = *p;
                node.vel = *v;
                placed[i] = true;
            }
        }
        for i in 0..self.nodes.len() {
            if placed[i] {
                continue;
            }
            let near = self.edges.iter().find_map(|e| match (e.a == i, e.b == i) {
                (true, _) if placed[e.b] => Some(e.b),
                (_, true) if placed[e.a] => Some(e.a),
                _ => None,
            });
            let seed = seed_pos(i, &self.nodes[i].key);
            self.nodes[i].pos = match near {
                Some(j) => self.nodes[j].pos + seed.normalized() * 30.0,
                None => seed,
            };
            placed[i] = true;
        }

        if first {
            // Settle most of the way before the first frame, within a budget
            // that keeps big libraries quick.
            let n = self.nodes.len().max(1);
            let steps = (4_000_000 / (n * n)).clamp(30, 300);
            self.alpha = 1.0;
            for _ in 0..steps {
                self.step();
            }
            self.want_fit = true;
            self.alpha = self.alpha.max(0.15);
        } else {
            self.alpha = self.alpha.max(0.5);
        }
        if self.selected.as_ref().is_some_and(|k| !self.nodes.iter().any(|n| &n.key == k)) {
            self.selected = None;
        }
        self.drag = None;
    }

    /// One step of the layout: nodes push apart, links pull together, and a
    /// weak pull keeps everything near the middle.
    fn step(&mut self) {
        if self.alpha < 0.004 {
            self.alpha = 0.0;
            return;
        }
        let n = self.nodes.len();
        let mut force = vec![Vec2::ZERO; n];
        for i in 0..n {
            for j in i + 1..n {
                let d = self.nodes[i].pos - self.nodes[j].pos;
                let d2 = d.length_sq().max(25.0);
                if d2 > 360_000.0 {
                    continue;
                }
                let strength = match (self.nodes[i].kind, self.nodes[j].kind) {
                    (Kind::Topic, Kind::Topic) => 2600.0,
                    (Kind::Doc, Kind::Doc) => 300.0,
                    _ => 700.0,
                };
                let f = d / d2.sqrt() * (strength / d2.sqrt());
                force[i] += f;
                force[j] -= f;
            }
        }
        for e in &self.edges {
            let d = self.nodes[e.b].pos - self.nodes[e.a].pos;
            let len = d.length().max(0.01);
            let (rest, k) = match e.kind {
                EdgeKind::Parent => (80.0, 0.06),
                EdgeKind::Shared(s) => (150.0 - 10.0 * (s.min(6) as f32), 0.012 + 0.004 * s.min(6) as f32),
                EdgeKind::Member => (46.0, 0.05),
                EdgeKind::Also => (110.0, 0.03),
            };
            let f = d / len * (len - rest) * k;
            force[e.a] += f;
            force[e.b] -= f;
        }
        for (i, node) in self.nodes.iter_mut().enumerate() {
            if self.drag == Some(i) {
                node.vel = Vec2::ZERO;
                continue;
            }
            let pull = if node.kind == Kind::Topic { 0.012 } else { 0.006 };
            let f = force[i] - node.pos * pull;
            node.vel = (node.vel + f * self.alpha) * 0.6;
            let v = node.vel.length();
            if v > 24.0 {
                node.vel *= 24.0 / v;
            }
            node.pos += node.vel;
        }
        self.alpha *= 0.985;
    }

    /// Zoom and pan so every node is in view.
    fn fit(&mut self, canvas: Rect) {
        if self.nodes.is_empty() {
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
            return;
        }
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for n in &self.nodes {
            lo = lo.min(n.pos);
            hi = hi.max(n.pos);
        }
        // Room in screen points around the nodes for the labels beside and
        // below them and the buttons along the top, at any zoom.
        let size = (hi - lo).max(Vec2::splat(80.0));
        let room = (canvas.size() - Vec2::new(160.0, 150.0)).max(Vec2::splat(60.0));
        self.zoom = (room.x / size.x).min(room.y / size.y).clamp(0.1, 1.6);
        self.pan = -(lo + hi) / 2.0 * self.zoom;
    }
}

impl Folio {
    /// The graph view of the library: the rest of `ui`, widened by `side` on
    /// the left and right and `below` at the bottom so it runs into the
    /// window's margins as one open canvas, with no box around it.
    pub(super) fn ui_graph(&mut self, ui: &mut egui::Ui, side: f32, below: f32) {
        let pal = self.pal;
        let mobile = self.mobile;
        self.graph.sync(&self.data);
        let room = ui.available_rect_before_wrap();
        ui.allocate_rect(room, Sense::hover());
        let canvas = Rect::from_min_max(Pos2::new(room.left() - side, room.top()), room.max + Vec2::new(side, below));
        let resp = ui.interact(canvas, ui.id().with("graph-canvas"), Sense::click_and_drag());
        // Coming in from the grids, the graph opens out from a little
        // smaller (drawing only; nothing is laid out again).
        let grow = 0.94 + 0.06 * self.shelf_ease;
        // A library search lights up matching documents, and topics whose
        // name matches or that hold a match.
        let q = self.search.trim().to_lowercase();
        let found: Option<(HashSet<String>, HashSet<String>)> = (!q.is_empty()).then(|| {
            let docs: HashSet<String> = self.search_hits().keys().cloned().collect();
            let topics = self
                .data
                .topics
                .iter()
                .filter(|t| t.name.to_lowercase().contains(&q) || self.data.pdfs.iter().any(|p| p.in_topic(&t.id) && docs.contains(&p.id)))
                .map(|t| t.id.clone())
                .collect();
            (docs, topics)
        });
        let g = &mut self.graph;
        if !g.moved && (canvas.size() - g.fit_size).length() > 1.0 {
            g.want_fit = true;
        }
        if g.zoom <= 0.0 || g.want_fit {
            g.fit(canvas);
            g.want_fit = false;
            g.fit_size = canvas.size();
        }
        let (mid, pan) = (canvas.center().to_vec2(), g.pan);
        let to_screen = move |p: Vec2, zoom: f32| (mid + (p * zoom + pan) * grow).to_pos2();

        // What's under the pointer: the nearest node within reach.
        let hover = resp.hover_pos();
        let pick = |g: &GraphView, at: Pos2| -> Option<usize> {
            let slop = if mobile { 14.0 } else { 5.0 };
            g.nodes
                .iter()
                .enumerate()
                .map(|(i, n)| (i, (to_screen(n.pos, g.zoom) - at).length() - (n.radius() * g.zoom.sqrt()).max(4.0)))
                .filter(|(_, d)| *d <= slop)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        };
        let hovered = hover.and_then(|p| pick(g, p));

        // Drag a node, or pan.
        if resp.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin());
            g.drag = origin.and_then(|p| pick(g, p));
        }
        if resp.dragged() {
            g.moved = true;
            let delta = resp.drag_delta();
            match g.drag {
                Some(i) => {
                    g.nodes[i].pos += delta / g.zoom;
                    g.alpha = g.alpha.max(0.25);
                }
                None => g.pan += delta,
            }
        }
        if resp.drag_stopped() {
            g.drag = None;
        }

        // Zoom about the pointer: wheel, Ctrl+wheel, or pinch.
        if let Some(at) = hover {
            let (scroll, pinch) = ui.input(|i| (i.raw_scroll_delta.y, i.zoom_delta()));
            #[cfg(target_os = "linux")]
            let pinch = pinch * self.pinch_factor;
            let factor = pinch * (scroll * 0.0018).exp();
            if (factor - 1.0).abs() > 1e-4 {
                g.moved = true;
                let new_zoom = (g.zoom * factor).clamp(0.1, 4.0);
                let world = ((at.to_vec2() - mid) / grow - g.pan) / g.zoom;
                g.pan += world * (g.zoom - new_zoom);
                g.zoom = new_zoom;
            }
        }
        let (mid, pan) = (canvas.center().to_vec2(), g.pan);
        let to_screen = move |p: Vec2, zoom: f32| (mid + (p * zoom + pan) * grow).to_pos2();

        // Click selects, double-click opens, a click on nothing clears.
        let mut open: Option<(Kind, String)> = None;
        if resp.clicked() {
            g.selected = hovered.map(|i| g.nodes[i].key.clone());
        }
        if resp.double_clicked() {
            if let Some(i) = hovered {
                open = Some((g.nodes[i].kind, g.nodes[i].id.clone()));
            }
        }
        if hovered.is_some() && g.drag.is_none() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }

        // Run the layout while it is still moving.
        if g.alpha > 0.0 {
            g.step();
            ui.ctx().request_repaint();
        }

        // What to bring forward: the hovered or selected node and its
        // neighbours; otherwise what the library search matches.
        let focus = hovered.or_else(|| g.selected.as_ref().and_then(|k| g.nodes.iter().position(|n| &n.key == k)));
        let lit: Option<HashSet<usize>> = if let Some(f) = focus {
            let mut s: HashSet<usize> = HashSet::from([f]);
            for e in &g.edges {
                if e.a == f {
                    s.insert(e.b);
                } else if e.b == f {
                    s.insert(e.a);
                }
            }
            Some(s)
        } else if let Some((docs, topics)) = &found {
            Some(
                g.nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| match n.kind {
                        Kind::Topic => topics.contains(&n.id),
                        Kind::Doc => docs.contains(&n.id),
                    })
                    .map(|(i, _)| i)
                    .collect(),
            )
        } else {
            None
        };
        let is_lit = |i: usize| lit.as_ref().is_none_or(|s| s.contains(&i));

        let painter = ui.painter_at(canvas);

        // Edges first, then nodes, then labels on top.
        for e in &g.edges {
            let (a, b) = (to_screen(g.nodes[e.a].pos, g.zoom), to_screen(g.nodes[e.b].pos, g.zoom));
            let on = lit.is_none() || (focus.is_some_and(|f| e.a == f || e.b == f)) || (focus.is_none() && is_lit(e.a) && is_lit(e.b));
            let dim = if on { 1.0 } else { 0.25 };
            match e.kind {
                EdgeKind::Parent => {
                    painter.line_segment([a, b], Stroke::new(1.4_f32, pal.txt_dim.gamma_multiply(0.75 * dim)));
                }
                EdgeKind::Shared(s) => {
                    let w = 0.8 + 0.35 * s.min(5) as f32;
                    painter.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(w, pal.txt_dim.gamma_multiply(0.5 * dim)), 5.0, 4.0));
                }
                EdgeKind::Member => {
                    painter.line_segment([a, b], Stroke::new(0.8_f32, pal.txt_dim.gamma_multiply(0.35 * dim)));
                }
                EdgeKind::Also => {
                    // A cross reference: dotted, in the accent, as it is a
                    // second home rather than the topic's place.
                    painter.extend(egui::Shape::dotted_line(&[a, b], pal.accent.gamma_multiply(0.7 * dim), 6.0, 1.3));
                }
            }
        }
        let selected = g.selected.as_ref().and_then(|k| g.nodes.iter().position(|n| &n.key == k));
        for (i, n) in g.nodes.iter().enumerate() {
            let c = to_screen(n.pos, g.zoom);
            if !canvas.expand(20.0).contains(c) {
                continue;
            }
            let r = (n.radius() * g.zoom.sqrt()).max(2.5);
            let a = if is_lit(i) { 1.0 } else { 0.22 };
            let fill = match n.kind {
                Kind::Topic => n.color,
                Kind::Doc => pal.txt_dim,
            };
            painter.circle(c, r, fill.gamma_multiply(a), Stroke::new(1.5_f32, pal.panel));
            if selected == Some(i) {
                painter.circle_stroke(c, r + 3.5, Stroke::new(1.5_f32, pal.accent));
            } else if hovered == Some(i) {
                painter.circle_stroke(c, r + 3.0, Stroke::new(1.0_f32, pal.txt_dim));
            }
        }
        for (i, n) in g.nodes.iter().enumerate() {
            let c = to_screen(n.pos, g.zoom);
            if !canvas.contains(c) {
                continue;
            }
            let near = hovered == Some(i) || selected == Some(i) || (lit.is_some() && is_lit(i) && lit.as_ref().is_some_and(|l| l.len() < 30));
            // Names show a little at a time: from far away a short, faint
            // start of the name, growing to the whole of it as you come
            // closer. The node under the pointer (and its neighbours) show
            // theirs in full.
            let reveal = if near {
                1.0
            } else {
                match n.kind {
                    Kind::Topic => ((g.zoom - 0.3) / 0.7).clamp(0.0, 1.0),
                    Kind::Doc => ((g.zoom - 0.75) / 0.9).clamp(0.0, 1.0),
                }
            };
            // Documents stay unnamed when far out, or the map is all words.
            if n.kind == Kind::Doc && reveal <= 0.0 {
                continue;
            }
            let size = if n.kind == Kind::Topic { 12.5 } else { 11.0 };
            let font = egui::FontId::proportional(size);
            let max_w = if near { 240.0 } else { 56.0 + reveal * 164.0 };
            let text = fit_text(&painter, &n.label, &font, max_w);
            let fade = 0.45 + 0.55 * reveal;
            let color = if !is_lit(i) {
                pal.txt_dim.gamma_multiply(0.35)
            } else if n.kind == Kind::Topic {
                pal.txt.gamma_multiply(fade)
            } else {
                pal.txt_dim.gamma_multiply(fade)
            };
            let galley = painter.layout_no_wrap(text, font, color);
            let r = (n.radius() * g.zoom.sqrt()).max(2.5);
            let top = Pos2::new(c.x - galley.size().x / 2.0, c.y + r + 3.0);
            // A backing of the canvas colour keeps labels clear of lines.
            painter.rect_filled(Rect::from_min_size(top, galley.size()).expand2(Vec2::new(3.0, 1.0)), CornerRadius::same(3), pal.bg.gamma_multiply(0.85));
            painter.galley(top, galley, color);
        }

        let (n_topics, show_docs) = (g.nodes.iter().filter(|n| n.kind == Kind::Topic).count(), g.show_docs);
        let sel = selected.map(|i| (g.nodes[i].kind, g.nodes[i].id.clone()));

        // Empty: nothing to draw yet.
        if g.nodes.is_empty() {
            let mut org = false;
            ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_center_size(canvas.center(), Vec2::new(canvas.width().min(360.0), 160.0))), |ui| {
                ui.vertical_centered(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    icon::draw(ui.painter(), Icon::Graph, ir, pal.txt_dim.gamma_multiply(0.6));
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new(tr("No topics yet")).color(pal.txt).size(15.0));
                    ui.add(egui::Label::new(egui::RichText::new(tr("Topics and the documents they share appear here as a map.")).color(pal.txt_dim).size(12.0)).wrap());
                    if self.data.pdfs.len() >= 2 && self.organize.is_none() {
                        ui.add_space(10.0);
                        org = settings::button(ui, &pal, Icon::Organize, tr("Organize by topic…"), if mobile { 46.0 } else { 32.0 }).clicked();
                    }
                });
            });
            if org {
                self.start_organize();
            }
        }

        // Controls, top right: documents on or off, fit, zoom.
        let bs = if mobile { 44.0 } else { 28.0 };
        let bar = Rect::from_min_size(Pos2::new(canvas.right() - 10.0 - bs * 4.0 - 6.0, canvas.top() + 10.0), Vec2::new(bs * 4.0 + 6.0, bs));
        let mut zoom_by = 1.0;
        let mut fit = false;
        let mut flip_docs = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
            ui.painter().rect(bar.expand(2.0), CornerRadius::same(8), pal.bg, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let tip = if show_docs { tr("Hide documents") } else { tr("Show documents") };
                flip_docs = icon::toggle(ui, Icon::File, bs, if show_docs { pal.accent } else { pal.txt_dim }, pal.accent.gamma_multiply(0.16), pal.card_hov, show_docs).on_hover_text(tip).clicked();
                fit = icon::button(ui, Icon::FitPage, bs, pal.txt_dim, pal.card_hov).on_hover_text(tr("Fit to view")).clicked();
                if icon::button(ui, Icon::ZoomOut, bs, pal.txt_dim, pal.card_hov).on_hover_text(tr("Zoom out")).clicked() {
                    zoom_by = 1.0 / 1.25;
                }
                if icon::button(ui, Icon::ZoomIn, bs, pal.txt_dim, pal.card_hov).on_hover_text(tr("Zoom in")).clicked() {
                    zoom_by = 1.25;
                }
            });
        });

        // Legend, bottom left: what the lines mean.
        if n_topics > 0 && !mobile {
            let mut rows: Vec<(u8, &str)> = if show_docs {
                vec![(0, tr("Subtopic")), (2, tr("Filed in topic"))]
            } else {
                vec![(0, tr("Subtopic")), (1, tr("Shares documents"))]
            };
            if self.data.topics.iter().any(|t| !t.also.is_empty()) {
                rows.insert(1, (3, tr("Also shown in")));
            }
            let font = egui::FontId::proportional(11.5);
            let w = rows.iter().map(|(_, l)| ui.painter().layout_no_wrap(l.to_string(), font.clone(), pal.txt_dim).size().x).fold(0.0, f32::max) + 52.0;
            let box_ = Rect::from_min_size(Pos2::new(canvas.left() + 10.0, canvas.bottom() - 10.0 - rows.len() as f32 * 20.0 - 12.0), Vec2::new(w, rows.len() as f32 * 20.0 + 12.0));
            if box_.width() < canvas.width() * 0.5 {
                painter.rect(box_, CornerRadius::same(8), pal.bg, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                for (k, (kind, label)) in rows.iter().enumerate() {
                    let y = box_.top() + 6.0 + 10.0 + k as f32 * 20.0;
                    let (a, b) = (Pos2::new(box_.left() + 10.0, y), Pos2::new(box_.left() + 34.0, y));
                    match kind {
                        0 => {
                            painter.line_segment([a, b], Stroke::new(1.4_f32, pal.txt_dim.gamma_multiply(0.75)));
                        }
                        1 => painter.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.2_f32, pal.txt_dim.gamma_multiply(0.6)), 5.0, 4.0)),
                        3 => painter.extend(egui::Shape::dotted_line(&[a, b], pal.accent.gamma_multiply(0.8), 6.0, 1.3)),
                        _ => {
                            painter.line_segment([a, b], Stroke::new(0.8_f32, pal.txt_dim.gamma_multiply(0.5)));
                        }
                    }
                    painter.text(Pos2::new(box_.left() + 42.0, y), egui::Align2::LEFT_CENTER, *label, font.clone(), pal.txt_dim);
                }
            }
        }

        // Details of the selected node, top left.
        if let Some((kind, id)) = sel {
            let card_w = (canvas.width() - bar.width() - 40.0).clamp(160.0, 300.0);
            let card = Rect::from_min_size(canvas.left_top() + Vec2::splat(10.0), Vec2::new(card_w, 0.0));
            let mut go = false;
            let inner = ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_size(card.min, Vec2::new(card_w, canvas.height() - 20.0))), |ui| {
                egui::Frame::new()
                    .fill(pal.bg)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(card_w - 24.0);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        go = self.graph_details(ui, kind, &id);
                    })
            });
            // Clicks on the card are not clicks on the canvas behind it.
            let _ = inner;
            if go {
                open = Some((kind, id));
            }
        }

        let g = &mut self.graph;
        if flip_docs {
            g.show_docs = !g.show_docs;
            g.want_fit = false;
        }
        if fit {
            g.want_fit = true;
            g.moved = false;
        }
        if zoom_by != 1.0 {
            g.moved = true;
            g.zoom = (g.zoom * zoom_by).clamp(0.1, 4.0);
            g.pan *= zoom_by;
        }
        match open {
            Some((Kind::Topic, id)) => self.filter = Filter::Topic(id),
            Some((Kind::Doc, id)) => {
                if let Some(p) = self.data.pdfs.iter().find(|p| p.id == id).cloned() {
                    self.open_reader(&p);
                }
            }
            None => {}
        }
    }

    /// The selected node's card. Returns true when "Open" was pressed.
    fn graph_details(&mut self, ui: &mut egui::Ui, kind: Kind, id: &str) -> bool {
        let pal = self.pal;
        let w = ui.available_width();
        let title = |ui: &mut egui::Ui, ic: Icon, tint: Color32, name: &str| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                icon::draw(ui.painter(), ic, r, tint);
                let font = egui::FontId::proportional(14.5);
                let shown = fit_text(ui.painter(), name, &font, w - 26.0);
                let elided = shown != one_line(name);
                let l = ui.label(egui::RichText::new(shown).color(pal.txt).size(14.5).strong());
                if elided {
                    l.on_hover_text(one_line(name));
                }
            });
        };
        let dim = |ui: &mut egui::Ui, text: &str| {
            ui.add(egui::Label::new(egui::RichText::new(text).color(pal.txt_dim).size(12.0)).wrap());
        };
        let bh = if self.mobile { 44.0 } else { 30.0 };
        match kind {
            Kind::Topic => {
                let Some(t) = self.data.topic(id).cloned() else { return false };
                title(ui, Icon::Folder, parse_hex(&t.color), &t.name);
                if t.parent.is_some() {
                    let path = self.data.topic_path(id);
                    let up = path.rsplit_once(" / ").map_or(path.as_str(), |(a, _)| a).to_string();
                    dim(ui, &trf!("Inside {path}", path = up));
                }
                let inside = self.data.topic_subtree(id);
                let docs = self.data.pdfs.iter().filter(|p| p.topic_ids.iter().any(|x| inside.contains(x))).count();
                let subs = self.data.topics.iter().filter(|x| x.parent.as_deref() == Some(id)).count();
                let mut line = if docs == 1 { tr("1 document").to_string() } else { trf!("{n} documents", n = docs) };
                if subs > 0 {
                    line = format!("{line} · {}", if subs == 1 { tr("1 subtopic").to_string() } else { trf!("{n} subtopics", n = subs) });
                }
                dim(ui, &line);
                // The topics it shares the most documents with.
                let mut related: Vec<(usize, String)> = self
                    .data
                    .topics
                    .iter()
                    .filter(|o| o.id != id && !inside.contains(&o.id))
                    .map(|o| (self.data.pdfs.iter().filter(|p| p.in_topic(id) && p.in_topic(&o.id)).count(), o.name.clone()))
                    .filter(|(n, _)| *n > 0)
                    .collect();
                related.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
                if !related.is_empty() {
                    let names: Vec<String> = related.iter().take(4).map(|(_, n)| one_line(n)).collect();
                    dim(ui, &trf!("Shares documents with {names}", names = names.join(", ")));
                }
                ui.add_space(6.0);
                settings::button(ui, &pal, Icon::Folder, tr("Show documents"), bh).clicked()
            }
            Kind::Doc => {
                let Some(p) = self.data.pdfs.iter().find(|p| p.id == id).cloned() else { return false };
                title(ui, Icon::File, pal.txt_dim, &self.shown_name(&p));
                let names: Vec<String> = p.topic_ids.iter().map(|t| self.data.topic_path(t)).filter(|n| !n.is_empty()).collect();
                if names.is_empty() {
                    dim(ui, tr("Not in any topic"));
                } else {
                    dim(ui, &names.join(" · "));
                }
                ui.add_space(6.0);
                settings::button(ui, &pal, Icon::Open, tr("Open"), bh).clicked()
            }
        }
    }
}
