//! Turned pages: the reader can show every page of a PDF or DjVu turned by
//! quarter turns. Nothing is rendered again: the page's bitmap is drawn
//! turned, and everything drawn on a page (links, highlights, notes, search
//! hits, the selection) is worked out on the page as it is, then carried to
//! the screen by a `Turn`. Highlights and notes therefore stay in the page's
//! own coordinates, the ones saved into the file.

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};

/// Quarter turns clockwise, 0–3.
pub(super) type Quarter = u8;

/// The size a page shows at once turned.
pub(super) fn shown_size((w, h): (f32, f32), q: Quarter) -> (f32, f32) {
    if q % 2 == 1 {
        (h, w)
    } else {
        (w, h)
    }
}

/// A point on the page (0..1 across and down) → where it shows on the turned
/// page (0..1 across and down).
pub(super) fn to_shown(p: Pos2, q: Quarter) -> Pos2 {
    match q % 4 {
        1 => Pos2::new(1.0 - p.y, p.x),
        2 => Pos2::new(1.0 - p.x, 1.0 - p.y),
        3 => Pos2::new(p.y, 1.0 - p.x),
        _ => p,
    }
}

/// The inverse of `to_shown`.
pub(super) fn from_shown(s: Pos2, q: Quarter) -> Pos2 {
    to_shown(s, (4 - q % 4) % 4)
}

/// One more quarter turn (`dir` 1: clockwise, -1: anticlockwise).
pub(super) fn turned(q: Quarter, dir: i32) -> Quarter {
    (q as i32 + dir).rem_euclid(4) as Quarter
}

/// A page drawn turned. Code that places things on a page works in the
/// page's own frame, as if the page were drawn unturned at `page.min` with
/// size `flat`; `screen` and `page_pos` carry positions between that frame
/// and the screen.
#[derive(Clone, Copy)]
pub(super) struct Turn {
    pub q: Quarter,
    /// Where the turned page is on screen.
    pub shown: Rect,
    /// The page unturned, at the same corner.
    pub flat: Rect,
}

impl Turn {
    /// `shown_rect` is the page on screen; `flat_size` its unturned size.
    pub fn new(q: Quarter, shown_rect: Rect, flat_size: Vec2) -> Self {
        Turn { q, shown: shown_rect, flat: Rect::from_min_size(shown_rect.min, flat_size) }
    }

    pub fn is_turned(&self) -> bool {
        !self.q.is_multiple_of(4)
    }

    /// A point in the page's frame → the screen.
    pub fn screen(&self, v: Pos2) -> Pos2 {
        if !self.is_turned() {
            return v;
        }
        let n = ((v - self.flat.min) / self.flat.size()).to_pos2();
        let s = to_shown(n, self.q);
        self.shown.min + s.to_vec2() * self.shown.size()
    }

    /// A rectangle in the page's frame → the screen.
    pub fn screen_rect(&self, r: Rect) -> Rect {
        if !self.is_turned() {
            return r;
        }
        Rect::from_two_pos(self.screen(r.min), self.screen(r.max))
    }

    /// A point on screen → the page's frame.
    pub fn page_pos(&self, q: Pos2) -> Pos2 {
        if !self.is_turned() {
            return q;
        }
        let s = ((q - self.shown.min) / self.shown.size()).to_pos2();
        let n = from_shown(s, self.q);
        self.flat.min + n.to_vec2() * self.flat.size()
    }

    /// The angle text on the page is drawn at, in radians.
    pub fn angle(&self) -> f32 {
        (self.q % 4) as f32 * std::f32::consts::FRAC_PI_2
    }
}

/// Paint a page bitmap into `rect` (the page on screen) turned by `q`.
/// `snap` puts its edges on whole pixels (sharp at rest, shaky in motion).
pub(super) fn paint_image(p: &egui::Painter, tex: egui::TextureId, rect: Rect, q: Quarter, snap: bool) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if q.is_multiple_of(4) && snap {
        p.image(tex, rect, uv, Color32::WHITE);
        return;
    }
    // Each corner on screen shows the texel of the page corner turned there.
    let mut mesh = egui::Mesh::with_texture(tex);
    for c in [Pos2::new(0.0, 0.0), Pos2::new(1.0, 0.0), Pos2::new(1.0, 1.0), Pos2::new(0.0, 1.0)] {
        let pos = rect.min + c.to_vec2() * rect.size();
        mesh.vertices.push(egui::epaint::Vertex { pos, uv: from_shown(c, q), color: Color32::WHITE });
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Pos2, b: Pos2) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn a_quarter_turn_moves_corners_clockwise() {
        // The page's top-left corner goes to the top right, and so on.
        assert!(near(to_shown(Pos2::new(0.0, 0.0), 1), Pos2::new(1.0, 0.0)));
        assert!(near(to_shown(Pos2::new(1.0, 0.0), 1), Pos2::new(1.0, 1.0)));
        assert!(near(to_shown(Pos2::new(0.0, 0.0), 2), Pos2::new(1.0, 1.0)));
        assert!(near(to_shown(Pos2::new(0.0, 0.0), 3), Pos2::new(0.0, 1.0)));
    }

    #[test]
    fn turning_back_gives_the_same_point() {
        let p = Pos2::new(0.2, 0.7);
        for q in 0..4 {
            assert!(near(from_shown(to_shown(p, q), q), p));
        }
        assert_eq!(turned(0, -1), 3);
        assert_eq!(turned(3, 1), 0);
        assert_eq!(shown_size((600.0, 800.0), 1), (800.0, 600.0));
    }

    #[test]
    fn screen_and_page_agree() {
        // A 100×200 page turned a quarter shows 200 wide, 100 tall.
        let t = Turn::new(1, Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(200.0, 100.0)), Vec2::new(100.0, 200.0));
        // Its top-left corner shows at the top right.
        assert!(near(t.screen(Pos2::new(10.0, 20.0)), Pos2::new(210.0, 20.0)));
        let q = Pos2::new(60.0, 50.0);
        assert!(near(t.screen(t.page_pos(q)), q));
        let r = t.screen_rect(Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(100.0, 10.0)));
        assert!(near(r.min, Pos2::new(200.0, 20.0)) && near(r.max, Pos2::new(210.0, 120.0)));
    }
}
