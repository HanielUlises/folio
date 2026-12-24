//! Folio's icon set: Lucide line icons (https://lucide.dev, ISC licence — see
//! `assets/icons/LICENSE`), embedded in the binary as SVG. Each icon is
//! rasterised at the exact pixel size it is shown at (accounting for the
//! screen's scale factor) and tinted to the theme colour, so it stays crisp
//! everywhere. Only the Google Drive mark below is still drawn by hand.

use eframe::egui::{self, Color32, Painter, Pos2, Rect, Vec2};
use egui::load::{SizeHint, TexturePoll};

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    Library,  // all documents
    Inbox,    // unsorted
    Folder,   // a topic
    Tag,      // a tag
    Contents, // table of contents / list
    DotsV,    // three vertical dots (overflow menu)
    Grid,     // flat grid view
    Groups,   // grouped-by-topic view
    Search,   // magnifier
    RotateLeft,  // turn the pages anticlockwise
    RotateRight, // turn the pages clockwise
    Plus,     // add
    Chevron,  // collapse indicator (points down when open)
    ChevronRight,
    Sidebar,  // panel toggle
    Hand,     // pan / drag tool
    Cursor,   // text-selection I-beam
    Marker,   // highlighter
    Account,  // signed-in user
    Save,     // write to disk
    Open,     // open a file
    Undo,
    Redo,
    FitWidth, // zoom so the page fills the width
    FitPage,  // zoom so the whole page is visible
    ChevronUp,
    Close,    // dismiss
    Copy,
    Success,  // operation completed
    Info,
    Warning,
    Error,
    File,     // a document
    Trash,    // delete
    Back,     // go back (chevron pointing left)
    Rename,   // pencil
    Export,   // download
    Import,   // upload
    ZoomIn,
    ZoomOut,
    Language,
    Palette,  // page colour / theme
    Settings, // settings (gear)
    Maximize, // enter full screen
    Minimize, // leave full screen
    Recent,   // continue reading (history)
    SaveCopy, // save to a new file
    Book,     // book layout: turn pages sideways
    Share,    // send a document to another app
    Note,     // a note written on the page
    Text,     // a text box written on the page
    Sign,     // a handwritten signature
    Eraser,   // clear a drawing
    Organize, // sort documents into topics
    Bold,
    Italic,
    AlignLeft,
    AlignCenter,
    AlignRight,
    CollapseAll, // fold every entry
    ExpandAll,   // unfold every entry
    SortAz,      // sort by name
    Graph,       // topics as a graph
    Link,        // a topic also shown inside another
    Similar,     // documents like this one
    Merge, // several files into one
    Split, // cut a file apart
    PageMinus, // pages taken out
    PageOut, // pages taken to a new file
    Image, // one picture
    Images, // pictures
    Hash, // page numbers
    Stamp, // watermark
    Crop, // trim pages
    Unlock, // password off
    Wrench, // mend
    Slides, // office documents
    Lab, // the PDF Lab
    Refresh, // read a file again
    Window, // a document in a window of its own
    Grid2,  // phone library: two columns
    Grid3,  // phone library: three columns
    List,   // phone library: a list
}

/// The embedded Lucide SVG for an icon: `(name, bytes)`.
macro_rules! lucide {
    ($name:literal) => {
        ($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")) as &'static [u8])
    };
}

impl Icon {
    const ALL: [Icon; 83] = [
        Icon::Library, Icon::Inbox, Icon::Folder, Icon::Tag, Icon::Contents, Icon::DotsV, Icon::Grid,
        Icon::Groups, Icon::Search, Icon::Plus, Icon::Chevron, Icon::ChevronRight, Icon::Sidebar,
        Icon::Hand, Icon::Cursor, Icon::Marker, Icon::Account, Icon::Save, Icon::Open, Icon::Undo,
        Icon::Redo, Icon::FitWidth, Icon::FitPage, Icon::ChevronUp, Icon::Close, Icon::Copy,
        Icon::Success, Icon::Info, Icon::Warning, Icon::Error, Icon::File, Icon::Trash,
        Icon::Back, Icon::Rename, Icon::Export, Icon::Import, Icon::ZoomIn, Icon::ZoomOut,
        Icon::Language, Icon::Palette, Icon::SaveCopy, Icon::Settings,
        Icon::Maximize, Icon::Minimize, Icon::Recent, Icon::Book, Icon::Share, Icon::Note, Icon::Text,
        Icon::Sign, Icon::Eraser, Icon::Organize, Icon::Bold, Icon::Italic, Icon::AlignLeft,
        Icon::AlignCenter, Icon::AlignRight, Icon::CollapseAll, Icon::ExpandAll, Icon::SortAz, Icon::Graph, Icon::Link, Icon::Similar,
        Icon::Merge, Icon::Split, Icon::PageMinus, Icon::PageOut, Icon::Image, Icon::Images, Icon::Hash, Icon::Stamp, Icon::Crop, Icon::Unlock, Icon::Wrench, Icon::Slides, Icon::Lab,
        Icon::RotateLeft, Icon::RotateRight, Icon::Refresh, Icon::Window, Icon::Grid2, Icon::Grid3, Icon::List,
    ];

    fn svg(self) -> (&'static str, &'static [u8]) {
        match self {
            Icon::Library => lucide!("library"),
            Icon::Inbox => lucide!("inbox"),
            Icon::Folder => lucide!("folder"),
            Icon::Tag => lucide!("tag"),
            Icon::Contents => lucide!("table-of-contents"),
            Icon::DotsV => lucide!("ellipsis-vertical"),
            Icon::Grid => lucide!("layout-grid"),
            Icon::Groups => lucide!("folders"),
            Icon::Search => lucide!("search"),
            Icon::RotateLeft => lucide!("rotate-ccw"),
            Icon::Window => lucide!("app-window"),
            Icon::Grid2 => lucide!("grid-2x2"),
            Icon::Grid3 => lucide!("grid-3x3"),
            Icon::List => lucide!("list"),
            Icon::RotateRight => lucide!("rotate-cw"),
            Icon::Plus => lucide!("plus"),
            Icon::Chevron => lucide!("chevron-down"),
            Icon::ChevronRight => lucide!("chevron-right"),
            Icon::ChevronUp => lucide!("chevron-up"),
            Icon::Sidebar => lucide!("panel-left"),
            Icon::Hand => lucide!("hand"),
            Icon::Cursor => lucide!("text-cursor"),
            Icon::Marker => lucide!("highlighter"),
            Icon::Account => lucide!("circle-user"),
            Icon::Save => lucide!("save"),
            Icon::Open => lucide!("folder-open"),
            Icon::Undo => lucide!("undo-2"),
            Icon::Redo => lucide!("redo-2"),
            Icon::FitWidth => lucide!("move-horizontal"),
            Icon::FitPage => lucide!("maximize"),
            Icon::Close => lucide!("x"),
            Icon::Copy => lucide!("copy"),
            Icon::Success => lucide!("circle-check"),
            Icon::Info => lucide!("info"),
            Icon::Warning => lucide!("triangle-exclamation-point"),
            Icon::Error => lucide!("circle-exclamation-point"),
            Icon::File => lucide!("file-text"),
            Icon::Trash => lucide!("trash"),
            Icon::Back => lucide!("chevron-left"),
            Icon::Rename => lucide!("pencil"),
            Icon::Export => lucide!("download"),
            Icon::Import => lucide!("upload"),
            Icon::ZoomIn => lucide!("zoom-in"),
            Icon::ZoomOut => lucide!("zoom-out"),
            Icon::Language => lucide!("languages"),
            Icon::Palette => lucide!("palette"),
            Icon::Settings => lucide!("settings"),
            Icon::Maximize => lucide!("expand"),
            Icon::Minimize => lucide!("shrink"),
            Icon::Recent => lucide!("history"),
            Icon::SaveCopy => lucide!("file-down"),
            Icon::Book => lucide!("book-open"),
            Icon::Share => lucide!("share-2"),
            Icon::Note => lucide!("sticky-note"),
            Icon::Text => lucide!("type"),
            Icon::Sign => lucide!("signature"),
            Icon::Eraser => lucide!("eraser"),
            Icon::Organize => lucide!("folder-tree"),
            Icon::Bold => lucide!("bold"),
            Icon::Italic => lucide!("italic"),
            Icon::AlignLeft => lucide!("align-left"),
            Icon::AlignCenter => lucide!("align-center"),
            Icon::AlignRight => lucide!("align-right"),
            Icon::CollapseAll => lucide!("chevrons-down-up"),
            Icon::ExpandAll => lucide!("chevrons-up-down"),
            Icon::SortAz => lucide!("arrow-down-a-z"),
            Icon::Graph => lucide!("waypoints"),
            Icon::Link => lucide!("link-2"),
            Icon::Similar => lucide!("file-search"),
            Icon::Merge => lucide!("combine"),
            Icon::Split => lucide!("scissors"),
            Icon::PageMinus => lucide!("file-minus"),
            Icon::PageOut => lucide!("file-output"),
            Icon::Image => lucide!("image"),
            Icon::Images => lucide!("images"),
            Icon::Hash => lucide!("hash"),
            Icon::Stamp => lucide!("stamp"),
            Icon::Crop => lucide!("crop"),
            Icon::Unlock => lucide!("lock-open"),
            Icon::Wrench => lucide!("wrench"),
            Icon::Slides => lucide!("presentation"),
            Icon::Lab => lucide!("flask-conical"),
            Icon::Refresh => lucide!("refresh-cw"),
        }
    }
}

/// The icon's address at one pixel size. egui caches textures by address
/// alone, so each size needs its own, or every use of an icon would share
/// the first size it was drawn at and be stretched (blurry on 1× screens).
fn uri(name: &str, px: u32) -> String {
    format!("bytes://folio-icon/{px}/{name}.svg")
}

/// The recoloured SVG sources, and which (icon, size) pairs egui knows.
static SVGS: std::sync::OnceLock<std::collections::HashMap<&'static str, std::sync::Arc<[u8]>>> = std::sync::OnceLock::new();
static SIZES: std::sync::Mutex<Vec<(&'static str, u32)>> = std::sync::Mutex::new(Vec::new());

/// Register the SVG loader and the icon set. Call once at startup.
///
/// Lucide strokes use `currentColor`, which an SVG renderer resolves to black;
/// the icons are recoloured white here so painting them with a tint yields
/// exactly the tint colour.
pub fn install(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);
    let svgs = SVGS.get_or_init(|| {
        Icon::ALL
            .iter()
            .map(|icon| {
                let (name, bytes) = icon.svg();
                let svg = String::from_utf8_lossy(bytes).replace("currentColor", "#ffffff");
                (name, std::sync::Arc::from(svg.into_bytes()))
            })
            .collect()
    });
    // Also at a size-free address, for egui widgets that load an icon
    // themselves (`egui::Image` with a fixed size).
    for (name, svg) in svgs {
        ctx.include_bytes(format!("bytes://folio-icon/{name}.svg"), egui::load::Bytes::Shared(svg.clone()));
    }
}

/// Draw `icon` centred in `rect`, tinted `color`, inscribed in the largest
/// centred square that fits. The square is snapped to whole physical pixels
/// and the SVG rasterised at exactly that size, so strokes stay sharp.
pub fn draw(p: &Painter, icon: Icon, rect: Rect, color: Color32) {
    draw_turned(p, icon, rect, color, 0.0);
}

/// `draw`, turned clockwise by `angle` radians about its centre (a fold
/// chevron turning as a list opens).
pub fn draw_turned(p: &Painter, icon: Icon, rect: Rect, color: Color32, angle: f32) {
    let ctx = p.ctx();
    let ppp = ctx.pixels_per_point();
    let side = rect.width().min(rect.height()) * 0.9;
    let px = (side * ppp).round().max(1.0);
    let size = px / ppp;
    let c = rect.center();
    let min = Pos2::new(((c.x - size / 2.0) * ppp).round() / ppp, ((c.y - size / 2.0) * ppp).round() / ppp);
    let target = Rect::from_min_size(min, Vec2::splat(size));
    let (name, _) = icon.svg();
    let px = px as u32;
    let u = uri(name, px);
    {
        let mut known = SIZES.lock().unwrap_or_else(|e| e.into_inner());
        if !known.contains(&(name, px)) {
            let Some(svg) = SVGS.get().and_then(|m| m.get(name)) else { return };
            ctx.include_bytes(u.clone(), egui::load::Bytes::Shared(svg.clone()));
            known.push((name, px));
        }
    }
    match ctx.try_load_texture(&u, egui::TextureOptions::LINEAR, SizeHint::Size(px, px)) {
        Ok(TexturePoll::Ready { texture }) if angle.abs() < 1e-3 => {
            p.image(texture.id, target, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), color);
        }
        Ok(TexturePoll::Ready { texture }) => {
            let mut mesh = egui::Mesh::with_texture(texture.id);
            mesh.add_rect_with_uv(target, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), color);
            mesh.rotate(egui::emath::Rot2::from_angle(angle), target.center());
            p.add(mesh);
        }
        Ok(TexturePoll::Pending { .. }) => ctx.request_repaint(),
        Err(_) => {}
    }
}

#[cfg(feature = "drive")]
/// The Google Drive triangular mark, filled. `colored` draws it in Drive's
/// blue/green/yellow; otherwise it is rendered in greys to signal a
/// disconnected state.
pub fn draw_drive(p: &Painter, rect: Rect, colored: bool) {
    use egui::{Shape, Stroke};
    let side = rect.width().min(rect.height());
    let sq = Rect::from_center_size(rect.center(), Vec2::splat(side));
    let pt = |nx: f32, ny: f32| Pos2::new(sq.left() + nx * sq.width(), sq.top() + ny * sq.height());
    let (t, l, r, c) = (pt(0.5, 0.13), pt(0.08, 0.87), pt(0.92, 0.87), pt(0.5, 0.62));
    let (blue, green, yellow) = if colored {
        (
            Color32::from_rgb(0x26, 0x84, 0xfc),
            Color32::from_rgb(0x00, 0xac, 0x47),
            Color32::from_rgb(0xff, 0xba, 0x00),
        )
    } else {
        (Color32::from_gray(0x66), Color32::from_gray(0x86), Color32::from_gray(0x9c))
    };
    let tri = |a: Pos2, b: Pos2, d: Pos2, col: Color32| {
        p.add(Shape::convex_polygon(vec![a, b, d], col, Stroke::NONE));
    };
    tri(l, r, c, blue); // bottom
    tri(l, t, c, yellow); // left
    tri(r, t, c, green); // right
}

/// Allocate a clickable, icon-only button of `size` px. Returns the response.
pub fn button(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32, hover_bg: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    // Hover fades in over a few frames; a press sinks the icon a little.
    let h = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), crate::app::motion(0.1));
    if h > 0.01 {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), hover_bg.gamma_multiply(h));
    }
    let tint = if resp.hovered() { color } else { color.gamma_multiply(0.85 + 0.15 * h) };
    let press = if resp.is_pointer_button_down_on() { 0.92 } else { 1.0 };
    let inner = Rect::from_center_size(rect.center(), rect.shrink(size * 0.2).size() * press);
    draw(ui.painter(), icon, inner, tint);
    resp
}

/// Icon-only toggle button. When `active`, it is drawn with a persistent
/// highlighted background so the selected tool reads at a glance (ISOTYPE:
/// the state is carried by the pictogram, not a text label).
pub fn toggle(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    color: Color32,
    active_bg: Color32,
    hover_bg: Color32,
    active: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    // Switching on and off eases; so does hover.
    let on = ui.ctx().animate_bool_with_time(resp.id.with("on"), active, crate::app::motion(0.14));
    let h = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), crate::app::motion(0.1));
    if h > 0.01 && on < 0.99 {
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), hover_bg.gamma_multiply(h * (1.0 - on)));
    }
    if on > 0.01 {
        let r = Rect::from_center_size(rect.center(), rect.size() * (0.8 + 0.2 * on));
        ui.painter().rect_filled(r, egui::CornerRadius::same(6), active_bg.gamma_multiply(on));
    }
    let tint = if active || resp.hovered() { color } else { color.gamma_multiply(0.85) };
    draw(ui.painter(), icon, rect.shrink(size * 0.2), tint);
    resp
}
