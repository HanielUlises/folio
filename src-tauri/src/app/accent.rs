//! The accent colour: Folio's gold, or one of four quieter alternatives. It
//! colours the interface's chrome (tabs, primary buttons, checks, the
//! wordmark, the window icon) and the default colour of a new topic. Colours
//! the user picked (topics, tags, highlights) keep theirs.

use super::*;

/// One accent, as it looks in each theme.
struct Accent {
    /// Stored in `AppData::accent`; "" is gold, the default.
    key: &'static str,
    /// On the dark theme. Also the topic colour and the window icon's.
    dark: Color32,
    /// The same, as a `#rrggbb` topic colour.
    hex: &'static str,
    /// On the light and sepia themes: deeper, to read on pale panels.
    light: Color32,
    /// Text and icons drawn on the accent, per theme (dark, light).
    ink: (Color32, Color32),
}

/// Gold first. Teal, slate, lavender and terracotta are muted, like the gold,
/// so they sit with the greys. Terracotta is the second warm one, an orange
/// clay clear of the red of errors. On the dark theme all five are light and
/// take black ink. On the
/// pale themes the gold stays light enough for black, while the deeper
/// others take white (black would fall under 4.5:1 on them).
const ACCENTS: [Accent; 5] = [
    Accent {
        key: "",
        dark: Color32::from_rgb(0xd4, 0xa8, 0x43),
        hex: "#d4a843",
        light: Color32::from_rgb(0xb8, 0x8a, 0x2a),
        ink: (Color32::BLACK, Color32::BLACK),
    },
    Accent {
        key: "teal",
        dark: Color32::from_rgb(0x5b, 0xa8, 0x9f),
        hex: "#5ba89f",
        light: Color32::from_rgb(0x2b, 0x76, 0x70),
        ink: (Color32::BLACK, Color32::WHITE),
    },
    Accent {
        key: "slate",
        dark: Color32::from_rgb(0x8e, 0xa4, 0xcc),
        hex: "#8ea4cc",
        light: Color32::from_rgb(0x4e, 0x6a, 0x98),
        ink: (Color32::BLACK, Color32::WHITE),
    },
    Accent {
        key: "lavender",
        dark: Color32::from_rgb(0xb3, 0x9d, 0xdb),
        hex: "#b39ddb",
        light: Color32::from_rgb(0x72, 0x5a, 0xa8),
        ink: (Color32::BLACK, Color32::WHITE),
    },
    Accent {
        key: "terracotta",
        dark: Color32::from_rgb(0xd0, 0x8a, 0x6e),
        hex: "#d08a6e",
        light: Color32::from_rgb(0xa4, 0x55, 0x3a),
        ink: (Color32::BLACK, Color32::WHITE),
    },
];

/// The accent stored under `key` (gold for anything unknown).
fn find(key: &str) -> &'static Accent {
    ACCENTS.iter().find(|a| a.key == key).unwrap_or(&ACCENTS[0])
}

fn label(key: &str) -> &'static str {
    match key {
        "teal" => tr("Teal"),
        "slate" => tr("Slate"),
        "lavender" => tr("Lavender"),
        "terracotta" => tr("Terracotta"),
        _ => tr("Gold"),
    }
}

impl Pal {
    /// The theme's palette in the chosen accent.
    pub(super) fn themed(theme: &str, accent: &str) -> Self {
        let mut pal = Self::from_name(theme);
        let a = find(accent);
        let dark = Self::is_dark(theme);
        pal.accent = if dark { a.dark } else { a.light };
        pal.on_accent = if dark { a.ink.0 } else { a.ink.1 };
        pal.swatch = a.hex;
        pal
    }
}

impl Folio {
    /// Switch the accent ("", "teal", "slate", "lavender" or "terracotta")
    /// and keep it.
    pub(super) fn set_accent(&mut self, ctx: &egui::Context, key: &str) {
        if self.data.accent == key {
            return;
        }
        self.data.accent = key.to_string();
        self.pal = Pal::themed(&self.data.theme, key);
        setup_style(ctx, &self.pal, Pal::is_dark(&self.data.theme));
        apply_icon(ctx, key);
        self.save();
    }
}

/// The colours offered for a topic or tag: the accent first when it isn't
/// already one of them, then the usual set.
pub(super) fn topic_colors(pal: &Pal) -> impl Iterator<Item = &'static str> {
    let own = pal.swatch;
    std::iter::once(own).filter(move |s| !PALETTE.contains(s)).chain(PALETTE.iter().copied())
}

/// Settings row: the accents as tabs, each with a small swatch. Returns the
/// key picked.
pub(super) fn choice(ui: &mut egui::Ui, pal: &Pal, dark: bool, current: &str) -> Option<&'static str> {
    ui.label(egui::RichText::new(tr("Accent colour")).color(pal.txt).size(15.0));
    let current = find(current).key;
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for a in &ACCENTS {
            let on = a.key == current;
            if swatch_chip(ui, pal, label(a.key), if dark { a.dark } else { a.light }, on).clicked() && !on {
                picked = Some(a.key);
            }
        }
    });
    ui.add_space(4.0);
    picked
}

/// A settings tab (as `browser::chip`) with a square of its colour before the
/// label.
fn swatch_chip(ui: &mut egui::Ui, pal: &Pal, text: &str, color: Color32, active: bool) -> egui::Response {
    let font = egui::FontId::proportional(14.0);
    let sq = 12.0;
    let text_w = ui.painter().layout_no_wrap(text.to_string(), font.clone(), pal.txt).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(sq + 7.0 + text_w + 20.0, 36.0), Sense::click());
    let p = ui.painter();
    if resp.is_pointer_button_down_on() || (resp.hovered() && !active) {
        p.rect_filled(rect, CornerRadius::same(6), pal.card_hov.gamma_multiply(0.6));
    }
    let y = rect.center().y - 1.0;
    let swatch = Rect::from_center_size(Pos2::new(rect.left() + 10.0 + sq / 2.0, y), Vec2::splat(sq));
    p.rect_filled(swatch, CornerRadius::same(3), color);
    p.rect_stroke(swatch, CornerRadius::same(3), Stroke::new(1.0_f32, pal.txt.gamma_multiply(0.12)), egui::StrokeKind::Inside);
    p.text(Pos2::new(swatch.right() + 7.0, y), egui::Align2::LEFT_CENTER, text, font, if active { pal.accent } else { pal.txt_dim });
    if active {
        let line = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.bottom() - 3.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 0.5));
        p.rect_filled(line, CornerRadius::same(2), pal.accent);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Give the window and taskbar icon the accent, and the launcher's too.
/// Best effort: the window icon shows on Windows and X11 (macOS and Wayland
/// keep the installed one); the launcher icon follows on Linux, where Folio
/// installs it itself (`integrate::launcher_icons`), and on Android, which
/// carries one per accent.
fn apply_icon(ctx: &egui::Context, key: &str) {
    #[cfg(not(target_os = "android"))]
    {
        let a = find(key);
        let Some(mut icon) = crate::window_icon() else { return };
        if !a.key.is_empty() {
            recolour(&mut icon.rgba, a.dark);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(std::sync::Arc::new(icon))));
    }
    #[cfg(target_os = "android")]
    let _ = ctx;
    launcher_icons(key);
}

/// At start-up: the window opens with the gold icon, so only another accent
/// needs sending. The launcher icons are always checked (they may be missing
/// or from an older version).
pub(super) fn startup_icon(ctx: &egui::Context, key: &str) {
    if find(key).key.is_empty() {
        launcher_icons(key);
    } else {
        apply_icon(ctx, key);
    }
}

/// Repaint the launcher icons in the accent, off the UI thread.
fn launcher_icons(key: &str) {
    // Android ships an icon per accent and shows the one asked for.
    if cfg!(target_os = "android") {
        crate::platform::set_launcher_icon(find(key).key);
        return;
    }
    // Only Linux has launcher icons Folio installs itself.
    if !cfg!(all(unix, not(any(target_os = "macos", target_os = "android")))) {
        return;
    }
    let a = find(key);
    let to = (!a.key.is_empty()).then_some(a.dark);
    std::thread::spawn(move || {
        crate::integrate::launcher_icons(&|png| match to {
            Some(c) => repaint_png(png, c).map_or(std::borrow::Cow::Borrowed(png), std::borrow::Cow::Owned),
            None => std::borrow::Cow::Borrowed(png),
        })
    });
}

/// A PNG with its gold swapped for `to`, encoded again as PNG.
fn repaint_png(png: &[u8], to: Color32) -> Option<Vec<u8>> {
    let mut img = image::load_from_memory(png).ok()?.to_rgba8();
    recolour(&mut img, to);
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// The icon's gold, a bright (255, 194, 14), drawn over near-neutral greys.
const ICON_GOLD: [f32; 3] = [255.0, 194.0, 14.0];

/// Swap the icon's gold for `to`. A pixel's share of gold comes from how far
/// red outweighs blue (the greys have about none), so the anti-aliased edges
/// blend into the new colour as they did into the gold.
fn recolour(rgba: &mut [u8], to: Color32) {
    let to = [to.r() as f32, to.g() as f32, to.b() as f32];
    for px in rgba.chunks_exact_mut(4) {
        let w = ((px[0] as f32 - px[2] as f32 + 3.0) / (ICON_GOLD[0] - ICON_GOLD[2] + 3.0)).clamp(0.0, 1.0);
        if w > 0.0 {
            for c in 0..3 {
                px[c] = (px[c] as f32 + w * (to[c] - ICON_GOLD[c])).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_accent_is_gold() {
        assert_eq!(find("nope").key, "");
        assert_eq!(Pal::themed("dark", "nope").accent, Pal::dark().accent);
        assert_eq!(Pal::themed("light", "").accent, Pal::light().accent);
    }

    #[test]
    fn each_theme_has_its_own_look() {
        let themes = Pal::themes();
        let bgs: std::collections::HashSet<_> = themes.iter().map(|(n, _)| Pal::themed(n, "").bg).collect();
        assert_eq!(bgs.len(), themes.len());
        // Text stands out from the background: light text on dark themes.
        for (n, _) in themes {
            let p = Pal::themed(n, "");
            let lum = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
            assert_eq!(Pal::is_dark(n), lum(p.txt) > lum(p.bg), "{n}");
        }
    }

    #[test]
    fn icon_gold_takes_the_accent() {
        let mut px = [255, 194, 14, 255, 30, 30, 34, 255];
        recolour(&mut px, Color32::from_rgb(0x5b, 0xa8, 0x9f));
        assert_eq!(&px[..4], &[0x5b, 0xa8, 0x9f, 255]);
        assert_eq!(&px[4..], &[30, 30, 34, 255]);
    }
}
