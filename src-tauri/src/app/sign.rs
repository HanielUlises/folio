//! Signing a document by hand. In signing mode you drag a box on a page where
//! the signature goes; a pad then fills the screen (held sideways on a phone)
//! to draw it. The signature is kept and offered again next time. "Save
//! signed copy" writes "name (signed).pdf" next to the original, with the
//! signature drawn into the page itself, adds it to the library and offers
//! to share it. The original file is never changed.

use super::*;
use crate::model::{Signature, INK_COLORS};

/// The reader's signing mode.
#[derive(Default)]
pub(super) struct Signing {
    /// Where the signature goes: (0-based page, the box dragged out, in
    /// normalised page coordinates `[x, y, w, h]`). The signature is fitted
    /// inside it, keeping its proportions.
    pub placed: Vec<(u32, [f32; 4])>,
    /// The box being dragged out: page, and its two corners (normalised).
    pub dragging: Option<(u32, Pos2, Pos2)>,
    /// The placed signature picked with a tap (to remove it).
    pub selected: Option<usize>,
    /// A signed copy is being written.
    pub saving: bool,
}

/// The signature pad.
pub(super) struct SignPad {
    /// Strokes in pad units: points divided by the pad's height, so a turn of
    /// the screen only rescales them.
    strokes: Vec<Vec<[f32; 2]>>,
    /// The box the signature goes into when done (none: just redrawing it).
    for_box: Option<(u32, [f32; 4])>,
    color: String,
    /// The pad still shows the saved signature, untouched.
    prefilled: bool,
}

/// Pen width, as a share of the pad's height.
const PEN: f32 = 0.011;

/// What the page asked of signing mode while being drawn.
#[derive(Default)]
pub(super) struct SignOut {
    /// A box was dragged out: draw the signature for it.
    pub new_box: Option<(u32, [f32; 4])>,
}

impl Folio {
    /// Enter signing mode on the open document.
    pub(super) fn start_signing(&mut self, ctx: &egui::Context) {
        let Some(r) = &mut self.reader else { return };
        if r.page_count == 0 {
            return;
        }
        if !crate::doc::writable(&r.path) {
            self.toast(ctx, tr(engine::ONLY_PDF));
            return;
        }
        r.sign = Some(Signing::default());
        r.tool = ReaderTool::Sign;
        r.selection = None;
        r.pending_delete = None;
        self.m_immersive = false;
        let hint = if self.mobile { tr("Drag a box on the page where your signature goes.") } else { tr("Drag a box where your signature goes.") };
        self.toast(ctx, hint);
    }

    fn stop_signing(&mut self) {
        if let Some(r) = &mut self.reader {
            r.sign = None;
            r.tool = ReaderTool::Pan;
        }
    }

    /// Open the pad: for a new box, or (`for_box` none) to redraw the
    /// saved signature.
    pub(super) fn open_pad(&mut self, for_box: Option<(u32, [f32; 4])>) {
        let saved = self.data.signature.as_ref();
        self.sign_pad = Some(SignPad {
            strokes: Vec::new(),
            for_box,
            color: saved.map_or(INK_COLORS[0].to_string(), |s| s.color.clone()),
            prefilled: saved.is_some(),
        });
        if self.mobile {
            platform::set_landscape(true);
        }
    }

    fn close_pad(&mut self) {
        self.sign_pad = None;
        if self.mobile {
            platform::set_landscape(false);
        }
    }

    /// Back / Escape while signing: close the pad, else let go of the picked
    /// signature, else leave signing mode. True when it took the key.
    pub(super) fn sign_escape(&mut self, ctx: &egui::Context) -> bool {
        let signing = self.reader.as_ref().is_some_and(|r| r.sign.is_some());
        if self.sign_pad.is_none() && !signing {
            return false;
        }
        if !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            return false;
        }
        if self.sign_pad.is_some() {
            self.close_pad();
        } else if let Some(s) = self.reader.as_mut().and_then(|r| r.sign.as_mut()).filter(|s| s.selected.is_some()) {
            s.selected = None;
        } else {
            self.stop_signing();
        }
        true
    }

    /// The bar along the bottom while signing: what to do next, Move/Place,
    /// and Cancel / Save signed copy.
    pub(super) fn ui_sign_bar(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let mobile = self.mobile;
        let has_sig = self.data.signature.is_some();
        let Some(r) = &mut self.reader else { return };
        let Some(s) = &r.sign else { return };
        let (n, saving, selected) = (s.placed.len(), s.saving, s.selected);
        let placing = r.tool == ReaderTool::Sign;
        let hint = if selected.is_some() {
            tr("Remove it, or tap elsewhere to keep it.").to_string()
        } else if !placing {
            tr("Scroll to the page, then choose Place.").to_string()
        } else if n == 0 {
            tr("Drag a box where your signature goes.").to_string()
        } else if n == 1 {
            tr("1 signature placed. Drag another box, or save.").to_string()
        } else {
            trf!("{n} signatures placed. Drag another box, or save.", n = n)
        };
        let (mut cancel, mut save, mut remove, mut redraw) = (false, false, false, false);
        let mut set_tool: Option<ReaderTool> = None;
        let h = if mobile { 120.0 } else { 50.0 };
        egui::TopBottomPanel::bottom(sid("sign-bar"))
            .exact_height(h)
            .frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(if mobile { 12 } else { 12 }, 0)).stroke(Stroke::new(1.0_f32, pal.border)))
            .show(ctx, |ui| {
                // Move / Place: a page can only be scrolled by dragging in Move.
                let mut tools = |ui: &mut egui::Ui, size: f32| {
                    let active_bg = pal.accent.gamma_multiply(0.32);
                    for (t, ic, label) in [(ReaderTool::Pan, Icon::Hand, tr("Move")), (ReaderTool::Sign, Icon::Sign, tr("Place"))] {
                        if icon::toggle(ui, ic, size, pal.txt, active_bg, pal.card_hov, r.tool == t).on_hover_text(label).clicked() {
                            set_tool = Some(t);
                        }
                    }
                };
                let save_label = if saving { tr("Saving…") } else { tr("Save signed copy") };
                if mobile {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.set_height(48.0);
                        let right = if selected.is_some() { 44.0 * 3.0 + 8.0 } else { 44.0 * 2.0 + if has_sig { 52.0 } else { 0.0 } };
                        let w = (ui.available_width() - right - 8.0).max(40.0);
                        // The hint may take two lines here.
                        ui.allocate_ui_with_layout(Vec2::new(w, 48.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.set_max_width(w);
                            ui.add(egui::Label::new(egui::RichText::new(&hint).color(pal.txt_dim).size(13.5)).wrap());
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            tools(ui, 44.0);
                            if selected.is_some() {
                                ui.add_space(8.0);
                                remove = icon::button(ui, Icon::Trash, 44.0, DANGER, DANGER.gamma_multiply(0.18)).clicked();
                            } else if has_sig {
                                ui.add_space(8.0);
                                redraw = icon::button(ui, Icon::Rename, 44.0, pal.txt, pal.card_hov).clicked();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let w = ((ui.available_width() - 10.0) / 2.0).floor();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let c = egui::Button::new(egui::RichText::new(tr("Cancel")).color(pal.txt).size(16.0)).fill(pal.card).corner_radius(CornerRadius::same(12));
                        cancel = ui.add_sized(Vec2::new(w, 50.0), c).clicked();
                        let b = egui::Button::new(egui::RichText::new(save_label).color(pal.on_accent).size(16.0).strong()).fill(pal.accent).corner_radius(CornerRadius::same(12));
                        save = ui.add_enabled_ui(n > 0 && !saving, |ui| ui.add_sized(Vec2::new(w, 50.0), b)).inner.clicked();
                    });
                } else {
                    ui.horizontal_centered(|ui| {
                        tools(ui, 28.0);
                        ui.separator();
                        // Buttons on the right first, so the hint gets what's left.
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let b = egui::Button::new(egui::RichText::new(save_label).color(pal.on_accent).strong())
                                .fill(pal.accent)
                                .min_size(Vec2::new(120.0, 32.0))
                                .corner_radius(CornerRadius::same(7));
                            save = ui.add_enabled(n > 0 && !saving, b).clicked();
                            let c = egui::Button::new(egui::RichText::new(tr("Cancel")).color(pal.txt)).min_size(Vec2::new(84.0, 32.0)).corner_radius(CornerRadius::same(7));
                            cancel = ui.add(c).on_hover_text(tip("Cancel", "Esc")).clicked();
                            ui.add_space(6.0);
                            if selected.is_some() {
                                remove = icon::button(ui, Icon::Trash, 28.0, DANGER, DANGER.gamma_multiply(0.18)).on_hover_text(tr("Remove signature")).clicked();
                            }
                            if has_sig {
                                redraw = icon::button(ui, Icon::Rename, 28.0, pal.txt, pal.card_hov).on_hover_text(tr("Redraw signature")).clicked();
                            }
                            let font = egui::FontId::proportional(13.0);
                            let w = (ui.available_width() - 8.0).max(30.0);
                            let shown = fit_text(ui.painter(), &hint, &font, w);
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.label(egui::RichText::new(shown).color(pal.txt_dim).size(13.0));
                            });
                        });
                    });
                }
            });
        if let Some(t) = set_tool {
            r.tool = t;
        }
        if remove {
            if let Some(s) = &mut r.sign {
                if let Some(i) = s.selected.take() {
                    if i < s.placed.len() {
                        s.placed.remove(i);
                    }
                }
            }
        }
        if cancel {
            self.stop_signing();
        } else if save {
            self.save_signed(ctx);
        } else if redraw {
            self.open_pad(None);
        }
    }

    /// The pad: a sheet of paper filling the screen to sign on.
    pub(super) fn ui_sign_pad(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let mobile = self.mobile;
        let saved = self.data.signature.clone();
        let screen = if mobile { self.safe_rect(ctx) } else { ctx.screen_rect() };
        let Some(pad) = &mut self.sign_pad else { return };
        let _ = backdrop(ctx, "sign-pad-backdrop");
        // The card: the whole (safe) screen on a phone; a wide sheet on a desktop.
        let card = if mobile {
            screen
        } else {
            let w = (screen.width() - 80.0).clamp(320.0, 900.0);
            let h = (w / 2.3 + 64.0).min(screen.height() - 60.0);
            Rect::from_center_size(screen.center(), Vec2::new(w, h))
        };
        let (mut done, mut cancel, mut clear) = (false, false, false);
        let mut set_color: Option<String> = None;
        egui::Area::new(egui::Id::new("sign-pad"))
            .order(egui::Order::Foreground)
            .fixed_pos(card.min)
            .show(ctx, |ui| {
                let (_, _) = ui.allocate_exact_size(card.size(), Sense::hover());
                let p = ui.painter().clone();
                let radius = if mobile { CornerRadius::ZERO } else { CornerRadius::same(12) };
                p.rect_filled(card, radius, pal.panel);
                if !mobile {
                    p.rect_stroke(card, radius, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                }
                // Header: close, title, ink colours, clear, done.
                let head = Rect::from_min_size(card.min, Vec2::new(card.width(), 56.0));
                let mut x = head.left() + 6.0;
                let close_r = Rect::from_min_size(Pos2::new(x, head.center().y - 22.0), Vec2::splat(44.0));
                let close = ui.interact(close_r, egui::Id::new("pad-close"), Sense::click());
                if close.hovered() {
                    p.rect_filled(close_r.shrink(4.0), CornerRadius::same(8), pal.card_hov);
                }
                icon::draw(&p, Icon::Close, close_r.shrink(12.0), pal.txt);
                cancel |= close.on_hover_text(tip("Cancel", "Esc")).clicked();
                x = close_r.right() + 6.0;
                // Right side, laid out from the edge inwards.
                let mut rx = head.right() - 10.0;
                let done_w = 96.0;
                let done_r = Rect::from_min_max(Pos2::new(rx - done_w, head.center().y - 20.0), Pos2::new(rx, head.center().y + 20.0));
                rx = done_r.left() - 8.0;
                let can_done = !pad.strokes.is_empty() || (pad.prefilled && saved.is_some());
                let done_resp = ui.interact(done_r, egui::Id::new("pad-done"), if can_done { Sense::click() } else { Sense::hover() });
                let fill = if !can_done { pal.accent.gamma_multiply(0.35) } else if done_resp.hovered() { pal.accent.gamma_multiply(0.85) } else { pal.accent };
                p.rect_filled(done_r, CornerRadius::same(10), fill);
                let font = egui::FontId::proportional(15.0);
                p.text(done_r.center(), egui::Align2::CENTER_CENTER, fit_text(&p, tr("Done"), &font, done_w - 12.0), font, pal.on_accent);
                done |= can_done && done_resp.clicked();
                let clear_r = Rect::from_min_max(Pos2::new(rx - 44.0, head.center().y - 22.0), Pos2::new(rx, head.center().y + 22.0));
                rx = clear_r.left() - 6.0;
                let clear_resp = ui.interact(clear_r, egui::Id::new("pad-clear"), Sense::click());
                if clear_resp.hovered() {
                    p.rect_filled(clear_r.shrink(4.0), CornerRadius::same(8), pal.card_hov);
                }
                icon::draw(&p, Icon::Eraser, clear_r.shrink(12.0), pal.txt);
                clear |= clear_resp.on_hover_text(tr("Clear")).clicked();
                for c in INK_COLORS.iter().rev() {
                    let r = Rect::from_min_max(Pos2::new(rx - 40.0, head.center().y - 20.0), Pos2::new(rx, head.center().y + 20.0));
                    rx = r.left();
                    let resp = ui.interact(r, egui::Id::new(("pad-ink", *c)), Sense::click());
                    // Each ink on a disc of paper, so dark ink shows on a dark bar.
                    p.circle_filled(r.center(), 12.5, Color32::WHITE);
                    p.circle_filled(r.center(), 8.0, parse_hex(c));
                    if pad.color == *c {
                        p.circle_stroke(r.center(), 15.5, Stroke::new(2.0_f32, pal.accent));
                    }
                    if resp.on_hover_text(tr("Ink colour")).clicked() {
                        set_color = Some(c.to_string());
                    }
                }
                let title_font = egui::FontId::proportional(16.0);
                let title_w = (rx - 8.0 - x).max(0.0);
                if title_w > 30.0 {
                    p.text(Pos2::new(x, head.center().y), egui::Align2::LEFT_CENTER, fit_text(&p, tr("Draw your signature"), &title_font, title_w), title_font, pal.txt);
                }

                // The paper. Always white with dark ink, like the page it goes on.
                let paper = Rect::from_min_max(Pos2::new(card.left() + 12.0, head.bottom()), card.max - Vec2::splat(12.0));
                if paper.height() < 40.0 || paper.width() < 40.0 {
                    return;
                }
                p.rect_filled(paper, CornerRadius::same(10), Color32::WHITE);
                let ph = paper.height();
                // A line to sign on, and a hint below it while the pad is empty.
                let base_y = paper.top() + ph * 0.72;
                let line_l = paper.left() + paper.width() * 0.08;
                let line_r = paper.right() - paper.width() * 0.08;
                p.line_segment([Pos2::new(line_l, base_y), Pos2::new(line_r, base_y)], Stroke::new(1.0_f32, Color32::from_gray(190)));
                if pad.strokes.is_empty() && !pad.prefilled {
                    let hint_font = egui::FontId::proportional(14.0);
                    let hint = fit_text(&p, tr("Sign above the line"), &hint_font, line_r - line_l);
                    p.text(Pos2::new(paper.center().x, base_y + 18.0), egui::Align2::CENTER_TOP, hint, hint_font, Color32::from_gray(150));
                }

                // The saved signature, shown until it's cleared or drawn on.
                if pad.prefilled {
                    pad.strokes = match &saved {
                        Some(sig) => prefill(sig, paper.width() / ph),
                        None => Vec::new(),
                    };
                }

                // Drawing: every pointer position this frame, not just the
                // last, so quick strokes stay smooth.
                let resp = ui.interact(paper, egui::Id::new("pad-paper"), Sense::click_and_drag());
                let to_pad = |pos: Pos2| -> [f32; 2] {
                    let q = paper.clamp(pos);
                    [(q.x - paper.left()) / ph, (q.y - paper.top()) / ph]
                };
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                }
                if resp.drag_started() {
                    pad.prefilled = false;
                    let start = resp.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.press_origin()));
                    if let Some(pos) = start {
                        pad.strokes.push(vec![to_pad(pos)]);
                    }
                }
                if resp.dragged() {
                    let moves: Vec<Pos2> = ui.input(|i| {
                        i.events
                            .iter()
                            .filter_map(|e| match e {
                                egui::Event::PointerMoved(p) => Some(*p),
                                egui::Event::Touch { pos, .. } => Some(*pos),
                                _ => None,
                            })
                            .collect()
                    });
                    let moves = if moves.is_empty() { resp.interact_pointer_pos().into_iter().collect() } else { moves };
                    if let Some(stroke) = pad.strokes.last_mut() {
                        for pos in moves {
                            let q = to_pad(pos);
                            // Skip points closer than about a pixel to the last.
                            if stroke.last().is_none_or(|l| (l[0] - q[0]).hypot(l[1] - q[1]) * ph > 1.0) {
                                stroke.push(q);
                            }
                        }
                    }
                } else if resp.clicked() {
                    // A tap is a dot (the dot on an i).
                    if let Some(pos) = resp.interact_pointer_pos() {
                        pad.prefilled = false;
                        pad.strokes.push(vec![to_pad(pos)]);
                    }
                }

                let ink = parse_hex(&pad.color);
                let width = (PEN * ph).max(1.5);
                let clipped = p.with_clip_rect(paper);
                for s in &pad.strokes {
                    let pts: Vec<Pos2> = s.iter().map(|q| Pos2::new(paper.left() + q[0] * ph, paper.top() + q[1] * ph)).collect();
                    draw_stroke(&clipped, &pts, width, ink);
                }
            });
        if let Some(c) = set_color {
            pad.color = c;
        }
        if clear {
            pad.strokes.clear();
            pad.prefilled = false;
        }
        if done {
            let strokes = pad.strokes.clone();
            let color = pad.color.clone();
            let for_box = pad.for_box;
            if let Some(sig) = Signature::from_strokes(&strokes, PEN, &color) {
                self.data.signature = Some(sig);
                self.save();
                if let Some(b) = for_box {
                    if let Some(s) = self.reader.as_mut().and_then(|r| r.sign.as_mut()) {
                        s.placed.push(b);
                        s.selected = None;
                    }
                }
            }
            self.close_pad();
        } else if cancel {
            self.close_pad();
        }
    }

    /// Write the signed copy: the signature fitted into each placed box.
    fn save_signed(&mut self, ctx: &egui::Context) {
        let Some(sig) = self.data.signature.clone() else { return };
        let Some(r) = &mut self.reader else { return };
        let Some(s) = &mut r.sign else { return };
        if s.placed.is_empty() || s.saving {
            return;
        }
        let places: Vec<(u32, [f32; 4])> = s
            .placed
            .iter()
            .map(|&(pg, b)| {
                // Fit in points (equal scale on both axes), then back to 0..1.
                let (w, h) = r.pages.get(pg as usize).and_then(|p| p.size_pts).unwrap_or(r.default_size);
                let f = sig.fit([b[0] * w, b[1] * h, b[2] * w, b[3] * h]);
                (pg, [f[0] / w, f[1] / h, f[2] / w, f[3] / h])
            })
            .collect();
        let Some(dest) = signed_dest(&r.path) else {
            self.notify(ctx, ToastKind::Error, tr("Couldn't save the signed copy"), Some(tr("Folio can't write there").to_string()));
            return;
        };
        s.saving = true;
        self.worker.send(Req::SaveSigned { path: r.path.clone(), dest: dest.to_string_lossy().into_owned(), sig, places });
        self.toast(ctx, tr("Saving…"));
    }

    /// The worker wrote (or failed to write) a signed copy.
    pub(super) fn signed_result(&mut self, ctx: &egui::Context, path: String, dest: String, result: Result<(), String>) {
        if let Some(s) = self.reader.as_mut().filter(|r| r.path == path).and_then(|r| r.sign.as_mut()) {
            s.saving = false;
        }
        match result {
            Ok(()) => {
                // Into the library, in the same topics and tags as the original.
                let mut entry = self.new_entry(std::path::Path::new(&dest));
                if let Some(orig) = self.data.pdfs.iter().find(|p| p.path == path) {
                    entry.topic_ids = orig.topic_ids.clone();
                    entry.tag_ids = orig.tag_ids.clone();
                }
                let id = entry.id.clone();
                self.data.pdfs.retain(|p| !same_file(&p.path, &dest));
                self.data.pdfs.push(entry);
                self.fresh.insert(id.clone(), ctx.input(|i| i.time));
                self.save();
                if self.reader.as_ref().is_some_and(|r| r.path == path) {
                    self.stop_signing();
                }
                self.signed_done = Some(id);
            }
            Err(e) => self.notify(ctx, ToastKind::Error, tr("Couldn't save the signed copy"), Some(e)),
        }
    }

    /// After saving: where the signed copy is, and ways to send it.
    pub(super) fn ui_signed_done(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        let Some(id) = self.signed_done.clone() else { return };
        let Some(pdf) = self.data.pdfs.iter().find(|p| p.id == id).cloned() else {
            self.signed_done = None;
            return;
        };
        let path = std::path::PathBuf::from(&pdf.path);
        let fname = path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        let folder = path.parent().map(|d| d.display().to_string()).unwrap_or_default();
        let mut dismiss = backdrop(ctx, "signed-backdrop");
        dismiss |= ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let (mut share, mut copy, mut show, mut open) = (false, false, false, false);
        let mobile = self.mobile;
        dialog(ctx, &pal, "signed-done", |ui| {
            dialog_header(ui, &pal, Icon::Success, Color32::from_rgb(0x4c, 0xb7, 0x82), tr("Signed copy saved"), Some(&format!("{fname}\n{folder}")));
            ui.spacing_mut().item_spacing.y = 2.0;
            if mobile {
                share = mobile::sheet_row(ui, &pal, Icon::Share, pal.txt, tr("Share"), true).clicked();
                open = mobile::sheet_row(ui, &pal, Icon::File, pal.txt, tr("Open the signed copy"), true).clicked();
                ui.add_space(8.0);
                let b = egui::Button::new(egui::RichText::new(tr("Done")).color(pal.txt).size(16.0)).fill(pal.card).corner_radius(CornerRadius::same(12));
                dismiss |= ui.add_sized(Vec2::new(ui.available_width(), 48.0), b).clicked();
            } else {
                copy = menu_item(ui, &pal, Icon::Copy, tr("Copy file"), None).on_hover_text(tr("Paste it into a chat, an email or a folder")).clicked();
                show = menu_item(ui, &pal, Icon::Open, tr("Show in folder"), None).clicked();
                open = menu_item(ui, &pal, Icon::File, tr("Open the signed copy"), None).clicked();
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = egui::Button::new(egui::RichText::new(tr("Done")).color(pal.on_accent).strong())
                        .fill(pal.accent)
                        .min_size(Vec2::new(84.0, 30.0))
                        .corner_radius(CornerRadius::same(7));
                    dismiss |= ui.add(b).clicked();
                });
            }
        });
        if share || copy || show {
            self.share_pdf(ctx, &pdf.id, &pdf.path, !show);
        }
        if open {
            self.open_reader(&pdf);
        }
        if dismiss || share || copy || show || open {
            self.signed_done = None;
        }
    }
}

/// Signing mode on one page: drag out a box, tap a placed signature to pick
/// it; and draw the placed signatures and the box being dragged.
#[allow(clippy::too_many_arguments)]
pub(super) fn sign_page(ui: &egui::Ui, sign: &mut Signing, sig: Option<&Signature>, pal: &Pal, idx: u32, rect: Rect, disp: Vec2, resp: &egui::Response, placing: bool, out: &mut SignOut) {
    let p = ui.painter();
    let to_norm = |pos: Pos2| Pos2::new(((pos.x - rect.left()) / disp.x).clamp(0.0, 1.0), ((pos.y - rect.top()) / disp.y).clamp(0.0, 1.0));
    let to_screen = |b: [f32; 4]| Rect::from_min_size(Pos2::new(rect.left() + b[0] * disp.x, rect.top() + b[1] * disp.y), Vec2::new(b[2] * disp.x, b[3] * disp.y));

    for (i, &(pg, b)) in sign.placed.iter().enumerate() {
        if pg != idx {
            continue;
        }
        let r = to_screen(b);
        if let Some(sig) = sig {
            let f = sig.fit([r.left(), r.top(), r.width(), r.height()]);
            draw_signature(p, sig, Rect::from_min_size(Pos2::new(f[0], f[1]), Vec2::new(f[2], f[3])));
        }
        let picked = sign.selected == Some(i);
        let stroke = if picked { Stroke::new(2.0_f32, pal.accent) } else { Stroke::new(1.0_f32, pal.accent.gamma_multiply(0.55)) };
        p.rect_stroke(r, CornerRadius::same(3), stroke, egui::StrokeKind::Outside);
    }

    if !placing {
        return;
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    if resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.press_origin())) {
            let n = to_norm(pos);
            sign.dragging = Some((idx, n, n));
            sign.selected = None;
        }
    } else if resp.dragged() {
        if let (Some(pos), Some((pg, a, _))) = (resp.interact_pointer_pos(), sign.dragging) {
            if pg == idx {
                sign.dragging = Some((pg, a, to_norm(pos)));
            }
        }
    } else if resp.clicked() {
        // A tap picks a placed signature, or lets go of the picked one.
        if let Some(pos) = resp.interact_pointer_pos() {
            let hit = sign.placed.iter().enumerate().rev().find(|(_, (pg, b))| *pg == idx && to_screen(*b).expand(6.0).contains(pos)).map(|(i, _)| i);
            sign.selected = hit;
        }
    }
    if resp.drag_stopped() {
        if let Some((pg, a, b)) = sign.dragging.take() {
            if pg == idx {
                let r = Rect::from_two_pos(a, b);
                // Ignore a box too small to sign in (a slip of the finger).
                if r.width() * disp.x >= 24.0 && r.height() * disp.y >= 12.0 {
                    out.new_box = Some((pg, [r.left(), r.top(), r.width(), r.height()]));
                }
            }
        }
    }
    if let Some((pg, a, b)) = sign.dragging {
        if pg == idx {
            let r = Rect::from_two_pos(a, b);
            let sr = to_screen([r.left(), r.top(), r.width(), r.height()]);
            p.rect_filled(sr, CornerRadius::same(3), pal.accent.gamma_multiply(0.12));
            p.rect_stroke(sr, CornerRadius::same(3), Stroke::new(1.5_f32, pal.accent), egui::StrokeKind::Outside);
        }
    }
}

/// Draw `sig` filling `r` (which should have its proportions).
pub(super) fn draw_signature(p: &egui::Painter, sig: &Signature, r: Rect) {
    let ink = parse_hex(&sig.color);
    let width = (sig.pen * r.height()).max(0.8);
    for s in &sig.strokes {
        let pts: Vec<Pos2> = s.iter().map(|q| Pos2::new(r.left() + q[0] * r.width(), r.top() + q[1] * r.height())).collect();
        draw_stroke(p, &pts, width, ink);
    }
}

/// One pen stroke with round ends (a single point is a dot).
fn draw_stroke(p: &egui::Painter, pts: &[Pos2], width: f32, ink: Color32) {
    match pts {
        [] => {}
        [one] => {
            p.circle_filled(*one, width / 2.0, ink);
        }
        _ => {
            p.add(egui::Shape::line(pts.to_vec(), Stroke::new(width, ink)));
            p.circle_filled(pts[0], width / 2.0, ink);
            p.circle_filled(pts[pts.len() - 1], width / 2.0, ink);
        }
    }
}

/// The saved signature laid out on a pad `aspect` times as wide as it is
/// high, in pad units (divided by the pad's height): centred on the line.
fn prefill(sig: &Signature, aspect: f32) -> Vec<Vec<[f32; 2]>> {
    // The area above the line, with a margin.
    let area = [aspect * 0.1, 0.18, aspect * 0.8, 0.52];
    let mut f = sig.fit(area);
    // Resting on the line (at 72% of the height), like a real signature.
    f[1] = 0.70 - f[3];
    sig.strokes.iter().map(|s| s.iter().map(|q| [f[0] + q[0] * f[2], f[1] + q[1] * f[3]]).collect()).collect()
}

/// Where a signed copy of `path` goes: "name (signed).pdf" next to it, or
/// in Documents or Downloads when that folder can't be written (or is
/// Folio's own cache), numbered if the name is taken.
fn signed_dest(path: &str) -> Option<std::path::PathBuf> {
    let src = std::path::Path::new(path);
    let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "document".into());
    let stem = file_stem_for(&stem);
    let cached = is_cached_copy(path) || src.starts_with(crate::paths::cache_dir());
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if !cached {
        if let Some(d) = src.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    for (_, d) in platform::quick_places() {
        dirs.push(d);
    }
    dirs.push(crate::paths::data_dir().join("Signed"));
    let label = tr("signed");
    for dir in dirs {
        let _ = std::fs::create_dir_all(&dir);
        if !writable(&dir) {
            continue;
        }
        for n in 1..1000 {
            let name = if n == 1 { format!("{stem} ({label}).pdf") } else { format!("{stem} ({label} {n}).pdf") };
            let candidate = dir.join(name);
            if !candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Whether Folio can create files in `dir`.
fn writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(format!(".folio-write-test-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}
