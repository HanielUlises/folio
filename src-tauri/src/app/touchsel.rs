//! Selecting text with a finger, the way phones do it: hold a word to pick
//! it up, drag on to take in more words, then pull either handle to adjust.
//! A magnifier shows the text the fingertip hides, and a small bar over the
//! finished selection copies or highlights it.
//!
//! It works in the Move and Select tools. While a finger is selecting
//! (`Reader::touch_sel`), the page neither scrolls, turns nor takes taps.

use super::*;

/// How long a finger rests on a word to pick it up, in seconds.
const HOLD: f64 = 0.4;
/// How far it may wander meanwhile, in points.
const HOLD_SLOP: f32 = 9.0;
/// How far from a word a held finger still picks it, in points.
const REACH: f32 = 18.0;
/// The knob at the end of a handle.
const KNOB: f32 = 6.5;
/// The handles, caret and magnifier: the selection's blue at full strength.
const INK: Color32 = Color32::from_rgb(0x1f, 0x8f, 0xe0);

/// What the finger holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum TouchSel {
    /// The word it picked up: dragging takes in whole words either way.
    Word { lo: usize, hi: usize, from: Pos2 },
    /// One end; `fixed` is the caret at the other, and `grab` how far the
    /// text being held is from the fingertip (which is below it).
    End { fixed: usize, grab: Vec2 },
}

/// The word nearest a spot on the page, within `reach` (both in page points).
fn word_by(chars: &[CharBox], x: f32, y: f32, reach: f32) -> Option<(usize, usize)> {
    let d = |c: &CharBox| axis_dist(c.x, c.x + c.w, x).hypot(axis_dist(c.y, c.y + c.h, y));
    let (i, c) = chars.iter().enumerate().filter(|(_, c)| !c.ch.is_whitespace()).min_by(|a, b| d(a.1).total_cmp(&d(b.1)))?;
    (d(c) <= reach).then(|| word_range(chars, i))
}

/// The selection (fixed caret, moving caret) with the finger's text at
/// `(x, y)`, in page points. `None`: it would come out empty.
fn drag_to(hold: TouchSel, chars: &[CharBox], lines: &[LineBox], x: f32, y: f32) -> Option<(usize, usize)> {
    match hold {
        TouchSel::Word { lo, hi, .. } => {
            let (a, b) = word_range(chars, char_at(chars, lines, x, y)?);
            // The word picked up always stays in.
            Some(if a < lo { (hi, a) } else { (lo, b.max(hi)) })
        }
        TouchSel::End { fixed, .. } => {
            let c = caret_at(chars, lines, x, y);
            (c != fixed).then_some((fixed, c))
        }
    }
}

/// Follow the finger, and draw the handles, the magnifier and the bar.
/// Called once the pages are drawn; `view` is the page view on screen.
pub(super) fn run(ui: &mut egui::Ui, f: &mut PageFrame, reader: &mut Reader, view: Rect, now: f64) {
    let ctx = ui.ctx().clone();
    if !f.fingers {
        reader.touch_sel = None;
        return;
    }
    let (down, pos, origin, since, multi, dt) = ctx.input(|i| {
        let p = &i.pointer;
        (p.primary_down(), p.interact_pos(), p.press_origin(), p.press_start_time(), i.multi_touch().is_some(), i.stable_dt.min(0.05))
    });
    let picks = matches!(f.tool, ReaderTool::Pan | ReaderTool::Select);

    // Let go (or a second finger came down): the selection is made.
    if reader.touch_sel.is_some() && (!down || multi || !picks) {
        reader.touch_sel = None;
        let text = reader.selection.as_ref().and_then(|s| Some(selection_text(reader.pages.get(s.page as usize - 1)?.chars.as_ref()?, s.start, s.end)));
        if let (Some(sel), Some(text)) = (&mut reader.selection, text) {
            sel.text = text;
        }
        ctx.request_repaint();
    }

    // Held on a word: pick it up.
    if let (None, true, false, Some(idx), Some(pos), Some(origin), Some(since)) = (reader.touch_sel, down && picks, multi || f.sel_drag, f.pressed_page, pos, origin, since) {
        if pos.distance(origin) < HOLD_SLOP && reader.lever_grab.is_none() && reader.book_drag.is_none() {
            let left = HOLD - (now - since);
            if left > 0.0 {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left + 0.005));
            } else if let Some(turn) = f.turn_of(idx) {
                let at = (turn.page_pos(pos) - turn.flat.min) / f.zoom;
                let word = reader.pages[idx as usize].chars.as_ref().and_then(|c| word_by(c, at.x, at.y, REACH / f.zoom));
                if let Some((lo, hi)) = word {
                    reader.selection = Some(Selection { page: idx + 1, start: lo, end: hi, text: String::new() });
                    reader.touch_sel = Some(TouchSel::Word { lo, hi, from: pos });
                    reader.pending_delete = None;
                    reader.pan_axis = None;
                    reader.pan_vel = Vec2::ZERO;
                    ctx.request_repaint();
                }
            }
        }
    }

    // Dragging: the selection follows the finger.
    if let (Some(hold), Some(pos), Some(page)) = (reader.touch_sel, pos, reader.selection.as_ref().map(|s| s.page)) {
        if let Some(turn) = f.turn_of(page - 1) {
            let (grab, moved) = match hold {
                TouchSel::Word { from, .. } => (Vec2::ZERO, pos.distance(from) > HOLD_SLOP),
                TouchSel::End { grab, .. } => (grab, true),
            };
            let at = (turn.page_pos(pos + grab) - turn.flat.min) / f.zoom;
            let slot = &reader.pages[page as usize - 1];
            if let (true, Some(chars), Some(lines)) = (moved, &slot.chars, &slot.lines) {
                if let Some((start, end)) = drag_to(hold, chars, lines, at.x, at.y) {
                    reader.selection = Some(Selection { page, start, end, text: String::new() });
                }
            }
            // Near the top or bottom of the view, the page scrolls along
            // while there is more of it that way.
            const EDGE: f32 = 52.0;
            if moved && !reader.book {
                let up = (view.top() + EDGE - pos.y).clamp(0.0, EDGE);
                let dn = (pos.y - (view.bottom() - EDGE)).clamp(0.0, EDGE);
                let v = if up > 0.0 && turn.shown.top() < view.top() {
                    -up
                } else if dn > 0.0 && turn.shown.bottom() > view.bottom() {
                    dn
                } else {
                    0.0
                };
                if v != 0.0 {
                    reader.set_offset = Some((reader.scroll_offset + v / EDGE * 700.0 * dt).max(0.0));
                    ctx.request_repaint();
                }
            }
        }
    }

    let Some((page, start, end, made)) = reader.selection.as_ref().filter(|s| s.start != s.end).map(|s| (s.page, s.start, s.end, !s.text.is_empty())) else { return };
    let Some(turn) = f.turn_of(page - 1) else { return };
    let slot = &reader.pages[page as usize - 1];
    let (Some(chars), Some(lines)) = (&slot.chars, &slot.lines) else { return };
    let on_page = |x: f32, y: f32| turn.flat.min + Vec2::new(x, y) * f.zoom;
    let rows: Vec<Rect> = selection_rects(chars, lines, start, end).into_iter().map(|(x0, y0, x1, y1)| Rect::from_min_max(on_page(x0, y0), on_page(x1, y1))).collect();
    let (Some(first), Some(last)) = (rows.first().copied(), rows.last().copied()) else { return };

    // The handles: a bar along each end, its knob above the start and below
    // the end, as on a phone.
    if picks && !f.sel_drag {
        let a = (turn.screen(first.left_bottom()), turn.screen(first.left_top()));
        let b = (turn.screen(last.right_top()), turn.screen(last.right_bottom()));
        let painter = ui.painter().with_clip_rect(view);
        let mut knobs = [Pos2::ZERO; 2];
        for (k, (foot, tip)) in [a, b].into_iter().enumerate() {
            let out = (tip - foot).normalized();
            knobs[k] = tip + out * (KNOB - 1.0);
            painter.line_segment([foot, tip], Stroke::new(2.0_f32, INK));
            painter.circle_filled(knobs[k], KNOB, INK);
        }
        if reader.touch_sel.is_none() {
            let mut held = false;
            for (k, (foot, _)) in [a, b].into_iter().enumerate() {
                let zone = Rect::from_two_pos(foot, knobs[k]).expand(4.0);
                let zone = Rect::from_center_size(zone.center(), zone.size().max(Vec2::splat(44.0))).intersect(view);
                if zone.is_positive() {
                    // Takes taps too, so one on a handle doesn't clear it all.
                    held |= ui.interact(zone, egui::Id::new(("sel-handle", k)), Sense::click_and_drag()).is_pointer_button_down_on();
                }
            }
            if let (true, true, false, Some(pos)) = (held, down, multi, pos) {
                // On a short word the two overlap: the nearer knob it is.
                let k = (pos.distance(knobs[1]) <= pos.distance(knobs[0])) as usize;
                let (foot, tip) = [a, b][k];
                let fixed = if k == 1 { start.min(end) } else { start.max(end) };
                reader.touch_sel = Some(TouchSel::End { fixed, grab: foot + (tip - foot) * 0.5 - pos });
                ctx.request_repaint();
            }
        }
    }

    // The magnifier, while a finger covers the text.
    if let (true, Some(pos), Some(tex), false) = (reader.touch_sel.is_some() || f.sel_drag, pos, &slot.texture, turn.is_turned()) {
        let row = if end > start { last } else { first };
        let x = match reader.touch_sel {
            Some(TouchSel::Word { .. }) => pos.x.clamp(row.left(), row.right()),
            _ => if end > start { row.right() } else { row.left() },
        };
        let caret = !matches!(reader.touch_sel, Some(TouchSel::Word { .. }));
        loupe(&ctx, f, tex.id(), turn.flat, &rows, (Pos2::new(x, row.center().y), row.height(), caret), pos, view);
    }

    // The bar, once the selection is made and the page has come to rest.
    if !picks || !made || reader.touch_sel.is_some() || f.sel_drag || reader.pending_delete.is_some() {
        return;
    }
    let still = now - reader.last_scroll_at;
    if still < 0.2 || !f.zoom_settled {
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
        return;
    }
    let area = rows.iter().map(|r| turn.screen_rect(*r)).reduce(|a, b| a.union(b)).expect("has rows");
    if !area.intersects(view) {
        return;
    }
    match bar(&ctx, f, area, view) {
        Some(BarAct::Copy) => {
            ctx.copy_text(selection_text(chars, start, end));
            f.copied = true;
            f.deselect = true;
        }
        Some(BarAct::Mark(c)) => {
            let size = slot.size_pts.unwrap_or(f.default_size);
            f.edits.push(Edit::Add(text_mark(slot, size, page, start, end, c)));
            f.deselect = true;
        }
        None => {}
    }
}

enum BarAct {
    Copy,
    Mark(&'static str),
}

/// "Copy" and the marker's colours, above the selection (`area`), or below
/// it when there's no room, or over it when it fills the view.
fn bar(ctx: &egui::Context, f: &PageFrame, area: Rect, view: Rect) -> Option<BarAct> {
    const H: f32 = 46.0;
    const DOT: f32 = 38.0;
    let pal = f.pal;
    let font = egui::FontId::proportional(15.0);
    let copy = ctx.fonts(|ft| ft.layout_no_wrap(tr("Copy").to_string(), font, pal.txt));
    let copy_w = copy.size().x + 34.0;
    let size = Vec2::new(copy_w + HL_COLORS.len() as f32 * DOT + 10.0, H);
    let gap = 2.0 * KNOB + 10.0;
    let y = if area.top() - gap - H >= view.top() + 6.0 {
        area.top() - gap - H
    } else if area.bottom() + gap + H <= view.bottom() - 6.0 {
        area.bottom() + gap
    } else {
        view.center().y - H / 2.0
    };
    let x = (area.intersect(view).center().x - size.x / 2.0).min(view.right() - 8.0 - size.x).max(view.left() + 8.0);
    egui::Area::new(egui::Id::new("sel-bar"))
        .order(egui::Order::Middle)
        .constrain(false)
        .fixed_pos(Pos2::new(x, y))
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::click());
            let p = ui.painter().clone();
            let round = CornerRadius::same(12);
            p.rect_filled(rect.translate(Vec2::new(0.0, 2.0)).expand(1.0), round, Color32::from_black_alpha(60));
            p.rect_filled(rect, round, pal.panel);
            p.rect_stroke(rect, round, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
            let mut act = None;
            let (copy_r, dots) = rect.split_left_right_at_x(rect.left() + copy_w);
            let r = ui.interact(copy_r, egui::Id::new("sel-copy"), Sense::click());
            if r.is_pointer_button_down_on() || r.hovered() {
                p.rect_filled(copy_r.shrink(4.0), CornerRadius::same(8), pal.card_hov);
            }
            p.galley(copy_r.center() - copy.size() / 2.0, copy.clone(), pal.txt);
            if r.clicked() {
                act = Some(BarAct::Copy);
            }
            p.vline(dots.left(), dots.y_range().shrink(11.0), Stroke::new(1.0_f32, pal.border));
            for (i, c) in HL_COLORS.iter().enumerate() {
                let cell = Rect::from_min_size(Pos2::new(dots.left() + 5.0 + i as f32 * DOT, rect.top()), Vec2::new(DOT, H));
                let r = ui.interact(cell, egui::Id::new(("sel-mark", i)), Sense::click());
                p.circle_filled(cell.center(), if r.is_pointer_button_down_on() { 13.0 } else { 11.0 }, parse_hex(c));
                if r.clicked() {
                    act = Some(BarAct::Mark(c));
                }
            }
            act
        })
        .inner
}

/// The text under the finger, magnified just above it. `spot` is the centre
/// of what it shows, the line's height there, and whether to draw the caret.
#[allow(clippy::too_many_arguments)]
fn loupe(ctx: &egui::Context, f: &PageFrame, tex: egui::TextureId, page: Rect, rows: &[Rect], spot: (Pos2, f32, bool), finger: Pos2, view: Rect) {
    const MAG: f32 = 1.45;
    const R: u8 = 16;
    let (at, line_h, caret) = spot;
    let size = Vec2::new(140.0, 54.0);
    // Clear of the fingertip and of the line itself; below when there is no
    // room above.
    let mut c = Pos2::new(finger.x, finger.y.min(at.y) - 62.0);
    if c.y - size.y / 2.0 < view.top() + 4.0 {
        c.y = finger.y.max(at.y) + 74.0;
    }
    c.x = c.x.min(view.right() - 6.0 - size.x / 2.0).max(view.left() + 6.0 + size.x / 2.0);
    let rect = Rect::from_center_size(c, size);
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("sel-loupe")));
    let round = CornerRadius::same(R);
    p.rect_filled(rect.translate(Vec2::new(0.0, 3.0)).expand(1.0), round, Color32::from_black_alpha(70));
    p.rect_filled(rect, round, f.paper);
    let src = Rect::from_center_size(at, size / MAG);
    let uv = |q: Pos2| ((q - page.min) / page.size()).to_pos2();
    p.add(egui::epaint::RectShape::filled(rect, round, Color32::WHITE).with_texture(tex, Rect::from_min_max(uv(src.min), uv(src.max))));
    for r in rows {
        let r = Rect::from_min_max(c + (r.min - at) * MAG, c + (r.max - at) * MAG).intersect(rect);
        if r.is_positive() {
            // A row reaching the rounded edges keeps to their shape.
            let near = |y: f32, edge: f32| (y - edge).abs() < R as f32 / 2.0;
            let (l, rt) = (r.left() <= rect.left(), r.right() >= rect.right());
            let (t, b) = (near(r.top(), rect.top()), near(r.bottom(), rect.bottom()));
            let k = |on: bool| if on { R } else { 0 };
            p.rect_filled(r, CornerRadius { nw: k(l && t), ne: k(rt && t), sw: k(l && b), se: k(rt && b) }, f.pal.select_fill);
        }
    }
    if caret {
        let h = (line_h * MAG / 2.0).min(size.y / 2.0 - 4.0);
        p.vline(c.x, c.y - h..=c.y + h, Stroke::new(2.0_f32, INK));
    }
    p.rect_stroke(rect, round, Stroke::new(1.0_f32, f.pal.border), egui::StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "one two" over "six ten", 10 points a glyph, lines 20 apart.
    fn page() -> (Vec<CharBox>, Vec<LineBox>) {
        let mut chars = Vec::new();
        for (row, text) in ["one two ", "six ten"].iter().enumerate() {
            for (i, ch) in text.chars().enumerate() {
                chars.push(CharBox { ch, x: i as f32 * 10.0, y: row as f32 * 20.0, w: 10.0, h: 12.0 });
            }
        }
        let lines = build_lines(&chars);
        (chars, lines)
    }

    #[test]
    fn holding_picks_the_nearest_word_within_reach() {
        let (chars, _) = page();
        assert_eq!(word_by(&chars, 52.0, 5.0, 4.0), Some((4, 7)));
        // Just under the line, and on the space beside a word.
        assert_eq!(word_by(&chars, 5.0, 14.0, 4.0), Some((0, 3)));
        assert_eq!(word_by(&chars, 32.0, 5.0, 4.0), Some((0, 3)));
        assert_eq!(word_by(&chars, 300.0, 300.0, 4.0), None);
    }

    #[test]
    fn dragging_on_takes_whole_words_and_keeps_the_first() {
        let (chars, lines) = page();
        let hold = TouchSel::Word { lo: 4, hi: 7, from: Pos2::ZERO };
        let range = |x, y| drag_to(hold, &chars, &lines, x, y).map(|(a, b)| (a.min(b), a.max(b)));
        assert_eq!(range(52.0, 5.0), Some((4, 7)));
        assert_eq!(range(12.0, 5.0), Some((0, 7)));
        assert_eq!(range(12.0, 25.0), Some((4, 11)));
    }

    #[test]
    fn a_handle_crosses_the_other_end_but_never_empties_it() {
        let (chars, lines) = page();
        let hold = TouchSel::End { fixed: 4, grab: Vec2::ZERO };
        assert_eq!(drag_to(hold, &chars, &lines, 69.0, 5.0), Some((4, 7)));
        assert_eq!(drag_to(hold, &chars, &lines, 1.0, 5.0), Some((4, 0)));
        assert_eq!(drag_to(hold, &chars, &lines, 40.0, 5.0), None);
    }
}
