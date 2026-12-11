//! Text boxes on the page: their typefaces, how their lines are laid out
//! and drawn, the handle that sets a box's width, and the style controls in
//! the text box dialog.
//!
//! The typefaces (assets/fonts, from Liberation) have the same letter
//! widths as the PDF standard fonts a box is saved in, and both sides wrap
//! with `model::text_box_lines`, so a box looks the same here and in any
//! other viewer.

use super::*;
use crate::model::{text_box_lines, TextAlign, TextFont, TextStyle};

/// Smallest and largest text size, in points.
pub(super) const MIN_SIZE: f32 = 6.0;
pub(super) const MAX_SIZE: f32 = 96.0;

macro_rules! font_file {
    ($name:literal) => {
        include_bytes!(concat!("../../assets/fonts/", $name, ".ttf")) as &'static [u8]
    };
}

/// The font files, by typeface and then regular, bold, italic, bold italic.
const FILES: [[&[u8]; 4]; 3] = [
    [font_file!("text-sans"), font_file!("text-sans-bold"), font_file!("text-sans-italic"), font_file!("text-sans-bolditalic")],
    [font_file!("text-serif"), font_file!("text-serif-bold"), font_file!("text-serif-italic"), font_file!("text-serif-bolditalic")],
    [font_file!("text-mono"), font_file!("text-mono-bold"), font_file!("text-mono-italic"), font_file!("text-mono-bolditalic")],
];

fn family_name(font: TextFont, variant: usize) -> String {
    format!("textbox-{}-{variant}", font as usize)
}

/// Make the text box typefaces available to egui.
pub(super) fn install_fonts(ctx: &egui::Context) {
    let mut defs = egui::FontDefinitions::default();
    // Characters these fonts lack fall back to the normal UI font.
    let fallback = defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default();
    for font in TextFont::ALL {
        for (variant, bytes) in FILES[font as usize].iter().enumerate() {
            let name = family_name(font, variant);
            defs.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
            let mut list = vec![name.clone()];
            list.extend(fallback.iter().cloned());
            defs.families.insert(egui::FontFamily::Name(name.into()), list);
        }
    }
    ctx.set_fonts(defs);
}

/// The font a text box in `style` is drawn in, at `px`.
pub(super) fn font_id(style: &TextStyle, px: f32) -> egui::FontId {
    let variant = style.bold as usize + 2 * style.italic as usize;
    egui::FontId::new(px, egui::FontFamily::Name(family_name(style.font, variant).into()))
}

/// A text box's lines and the width of each, in points: wrapped to the box
/// when it has a width of its own (`box_w`, in points).
pub(super) fn lines(ctx: &egui::Context, text: &str, size: f32, style: &TextStyle, box_w: Option<f32>) -> Vec<(String, f32)> {
    let font = font_id(style, size);
    ctx.fonts(|f| {
        let measure = |s: &str| if s.is_empty() { 0.0 } else { f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x };
        let wrap = box_w.filter(|_| style.wrap).map(|w| (w - 2.0 * TEXT_PAD * size).max(size));
        text_box_lines(text, wrap, measure).into_iter().map(|l| {
            let w = measure(&l);
            (l, w)
        }).collect()
    })
}

/// Size `mark`'s box to its text on a page of `w_pts` × `h_pts`: as wide as
/// its longest line (unless it has a width of its own), as tall as its
/// lines, and kept on the page.
pub(super) fn fit(ctx: &egui::Context, mark: &mut PdfHighlight, w_pts: f32, h_pts: f32) {
    let Some(r) = mark.rects.first().copied() else { return };
    let size = mark.size.max(1.0);
    let shown = lines(ctx, &mark.note, size, &mark.style, Some(r.w * w_pts));
    let w = if mark.style.wrap {
        r.w
    } else {
        let widest = shown.iter().map(|l| l.1).fold(0.0, f32::max);
        (widest + 2.0 * TEXT_PAD * size) / w_pts
    }
    .min(1.0);
    let h = (text_box_height(shown.len(), size) / h_pts).min(1.0);
    mark.rects[0] = HighlightRect { x: r.x.min(1.0 - w).max(0.0), y: r.y.min(1.0 - h).max(0.0), w, h };
}

/// Draw a text box's text in `b` (its box in the page's frame) at `zoom`
/// pixels per point, turned with the page by `turn`.
pub(super) fn draw(p: &egui::Painter, ctx: &egui::Context, hl: &PdfHighlight, b: Rect, zoom: f32, turn: &super::rotate::Turn) {
    let size = hl.size.max(1.0);
    let px = size * zoom;
    let col = parse_hex(&hl.color);
    let font = font_id(&hl.style, px);
    let pad = TEXT_PAD * px;
    for (i, (line, w)) in lines(ctx, &hl.note, size, &hl.style, Some(b.width() / zoom)).iter().enumerate() {
        let w = w * zoom;
        let x = match hl.style.align {
            TextAlign::Left => b.left() + pad,
            TextAlign::Center => b.center().x - w / 2.0,
            TextAlign::Right => b.right() - pad - w,
        };
        let y = b.top() + (TEXT_PAD + i as f32 * TEXT_LEAD) * px + (TEXT_LEAD - 1.0) * px * 0.5;
        if turn.is_turned() {
            let galley = p.layout_no_wrap(line.clone(), font.clone(), col);
            p.add(egui::epaint::TextShape::new(turn.screen(Pos2::new(x, y)), galley, col).with_angle(turn.angle()));
        } else {
            p.text(Pos2::new(x, y), egui::Align2::LEFT_TOP, line, font.clone(), col);
        }
    }
}

/// The handle on a box's bottom-right corner that sets its width.
pub(super) fn handle_rect(b: Rect, mobile: bool) -> Rect {
    // Drawn small, but easy to grab (44 pt on a phone).
    let grab = if mobile { 44.0 } else { 16.0 };
    Rect::from_center_size(b.right_bottom(), Vec2::splat(grab))
}

/// The handle, drawn at `c` (the box's bottom-right corner on screen).
pub(super) fn draw_handle(p: &egui::Painter, pal: &Pal, c: Pos2, hot: bool) {
    let s = 9.0;
    let sq = Rect::from_center_size(c, Vec2::splat(s));
    p.rect_filled(sq, CornerRadius::same(2), if hot { pal.accent } else { Color32::WHITE });
    p.rect_stroke(sq, CornerRadius::same(2), Stroke::new(1.2_f32, pal.accent), egui::StrokeKind::Inside);
}

/// A text box whose width is being dragged.
pub(super) struct TextResize {
    pub id: String,
    /// Its width now (normalised).
    pub w: f32,
}

/// One square button of the style controls.
fn chip(ui: &mut egui::Ui, pal: &Pal, cell: f32, on: bool, paint: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
    let inner = rect.shrink(cell * 0.06);
    if on {
        ui.painter().rect_filled(inner, CornerRadius::same(6), pal.accent.gamma_multiply(0.22));
    } else if resp.hovered() {
        ui.painter().rect_filled(inner, CornerRadius::same(6), pal.card_hov);
    }
    paint(ui.painter(), rect, if on { pal.accent } else { pal.txt });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn icon_chip(ui: &mut egui::Ui, pal: &Pal, cell: f32, on: bool, ic: Icon) -> egui::Response {
    chip(ui, pal, cell, on, |p, r, c| icon::draw(p, ic, Rect::from_center_size(r.center(), Vec2::splat(cell * 0.5)), c))
}

/// The dialog's text box controls: typeface, bold, italic, alignment, a
/// finer size, and (for a box with a width of its own) fitting it back to
/// its text. True when something changed.
pub(super) fn style_controls(ui: &mut egui::Ui, pal: &Pal, mobile: bool, style: &mut TextStyle, size: &mut f32) -> bool {
    let before = (*style, *size);
    let cell = if mobile { 44.0 } else { 26.0 };
    let row = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
        ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), cell), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = if mobile { 2.0 } else { 4.0 };
            add(ui);
        });
    };
    row(ui, &mut |ui| {
        for (font, label) in [(TextFont::Sans, tr("Sans serif")), (TextFont::Serif, tr("Serif")), (TextFont::Mono, tr("Monospaced"))] {
            let face = TextStyle { font, ..TextStyle::default() };
            if chip(ui, pal, cell, style.font == font, |p, r, c| {
                p.text(r.center(), egui::Align2::CENTER_CENTER, "Aa", font_id(&face, cell * 0.5), c);
            })
            .on_hover_text(label)
            .clicked()
            {
                style.font = font;
            }
        }
        ui.add_space(if mobile { 8.0 } else { 10.0 });
        if icon_chip(ui, pal, cell, style.bold, Icon::Bold).on_hover_text(tr("Bold")).clicked() {
            style.bold = !style.bold;
        }
        if icon_chip(ui, pal, cell, style.italic, Icon::Italic).on_hover_text(tr("Italic")).clicked() {
            style.italic = !style.italic;
        }
        if style.wrap {
            ui.add_space(if mobile { 8.0 } else { 10.0 });
            let b = egui::Button::new(egui::RichText::new(tr("Fit to text")).color(pal.txt).size(if mobile { 15.0 } else { 12.5 }))
                .min_size(Vec2::new(0.0, cell - 4.0))
                .corner_radius(CornerRadius::same(6));
            if ui.add(b).on_hover_text(tr("Make the box as wide as its text again")).clicked() {
                style.wrap = false;
            }
        }
    });
    ui.add_space(if mobile { 4.0 } else { 2.0 });
    row(ui, &mut |ui| {
        for (align, ic, label) in [(TextAlign::Left, Icon::AlignLeft, tr("Align left")), (TextAlign::Center, Icon::AlignCenter, tr("Centre")), (TextAlign::Right, Icon::AlignRight, tr("Align right"))] {
            if icon_chip(ui, pal, cell, style.align == align, ic).on_hover_text(label).clicked() {
                style.align = align;
            }
        }
        ui.add_space(if mobile { 8.0 } else { 10.0 });
        // A finer size than the three presets: one point at a time.
        if chip(ui, pal, cell, false, |p, r, c| {
            p.line_segment([r.center() - Vec2::new(cell * 0.16, 0.0), r.center() + Vec2::new(cell * 0.16, 0.0)], Stroke::new(1.8_f32, c));
        })
        .on_hover_text(tr("Smaller"))
        .clicked()
        {
            *size = (size.round() - 1.0).max(MIN_SIZE);
        }
        let label = trf!("{n} pt", n = size.round() as i32);
        let (r, _) = ui.allocate_exact_size(Vec2::new(if mobile { 52.0 } else { 40.0 }, cell), Sense::hover());
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(if mobile { 15.0 } else { 12.5 }), pal.txt);
        if chip(ui, pal, cell, false, |p, r, c| {
            let d = cell * 0.16;
            p.line_segment([r.center() - Vec2::new(d, 0.0), r.center() + Vec2::new(d, 0.0)], Stroke::new(1.8_f32, c));
            p.line_segment([r.center() - Vec2::new(0.0, d), r.center() + Vec2::new(0.0, d)], Stroke::new(1.8_f32, c));
        })
        .on_hover_text(tr("Larger"))
        .clicked()
        {
            *size = (size.round() + 1.0).min(MAX_SIZE);
        }
    });
    before != (*style, *size)
}
