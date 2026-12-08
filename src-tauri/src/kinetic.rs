//! Kinetic scrolling ("inertia") for mouse wheels and trackpads.
//!
//! egui moves the view exactly as far as each wheel event says and stops dead,
//! and winit doesn't deliver the momentum that trackpads have elsewhere. This
//! rewrites the raw input before egui sees it:
//!
//! - A mouse-wheel notch gives the view a push: it starts fast and slows down
//!   smoothly (exponential friction). Quick spins add up and go further.
//! - A trackpad scroll follows the fingers exactly; when they lift, the view
//!   keeps gliding at the speed they were moving and then slows to a stop.
//! - Clicking, touching or pressing a key stops the glide at once.
//!
//! Ctrl/⌘ + wheel (zoom) is left alone.

use eframe::egui::{self, Event, MouseWheelUnit, Vec2};

/// How quickly a glide slows down (1/s). Higher stops sooner; with
/// exponential decay the total glide is `speed / FRICTION`.
const FRICTION: f32 = 5.0;
/// Distance of one wheel notch before the speed multiplier, in points.
const NOTCH: f32 = 50.0;
/// Below this speed (points/s) a glide ends.
const STOP_SPEED: f32 = 12.0;
/// A trackpad lift faster than this (points/s) keeps gliding.
const FLING_SPEED: f32 = 150.0;
/// No trackpad events for this long (s) means the fingers lifted.
const LIFT_GAP: f64 = 0.05;

#[derive(Default)]
pub struct Kinetic {
    /// Current glide velocity (points/s, in egui's wheel-delta direction).
    vel: Vec2,
    /// Smoothed trackpad velocity while the fingers are down.
    pad_vel: Vec2,
    pad_active: bool,
    last_pad: f64,
    last_frame: f64,
}

impl Kinetic {
    /// End any glide at once (a page turned under it).
    pub fn stop(&mut self) {
        self.vel = Vec2::ZERO;
        self.pad_vel = Vec2::ZERO;
        self.pad_active = false;
    }

    /// Rewrite this frame's wheel events. `speed` scales all scrolling.
    /// Returns true while gliding (the caller should repaint).
    /// Scrolling without the glide: a wheel notch moves a fixed step at once.
    pub fn plain(&mut self, raw: &mut egui::RawInput, speed: f32) {
        self.vel = Vec2::ZERO;
        let page = raw.screen_rect.map_or(800.0, |r| r.height());
        for e in &mut raw.events {
            if let Event::MouseWheel { unit, delta, modifiers } = e {
                if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
                    continue;
                }
                let per = match unit {
                    MouseWheelUnit::Line => NOTCH,
                    MouseWheelUnit::Page => page,
                    MouseWheelUnit::Point => 1.0,
                };
                *delta *= per * speed;
                *unit = MouseWheelUnit::Point;
            }
        }
    }

    pub fn process(&mut self, raw: &mut egui::RawInput, speed: f32) -> bool {
        let now = raw.time.unwrap_or(self.last_frame);
        let dt = ((now - self.last_frame) as f32).clamp(1.0 / 240.0, 0.1);
        self.last_frame = now;
        let page = raw.screen_rect.map_or(800.0, |r| r.height());

        // Any deliberate action stops the glide.
        let stop = raw.events.iter().any(|e| {
            matches!(e, Event::PointerButton { pressed: true, .. } | Event::Key { pressed: true, .. } | Event::Touch { .. })
        });
        if stop {
            self.vel = Vec2::ZERO;
        }

        let mut pad_delta = Vec2::ZERO;
        let mut pad_seen = false;
        raw.events.retain_mut(|e| {
            let Event::MouseWheel { unit, delta, modifiers } = e else { return true };
            if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
                return true; // zoom: untouched
            }
            match unit {
                // A wheel: turn the notch into a push (consumed here; the
                // glide below emits the movement).
                MouseWheelUnit::Line | MouseWheelUnit::Page => {
                    let per = if *unit == MouseWheelUnit::Line { NOTCH } else { page };
                    let push = *delta * per * speed * FRICTION;
                    // Reversing direction cancels the old glide first.
                    if push.y * self.vel.y < 0.0 {
                        self.vel.y = 0.0;
                    }
                    if push.x * self.vel.x < 0.0 {
                        self.vel.x = 0.0;
                    }
                    self.vel += push;
                    false
                }
                // A trackpad: follow the fingers 1:1 (times speed).
                MouseWheelUnit::Point => {
                    *delta *= speed;
                    pad_delta += *delta;
                    pad_seen = true;
                    true
                }
            }
        });

        if pad_seen {
            // Fingers are moving: no glide, but remember how fast.
            self.vel = Vec2::ZERO;
            let inst = pad_delta / dt;
            self.pad_vel = if self.pad_active { self.pad_vel * 0.5 + inst * 0.5 } else { inst };
            self.pad_active = true;
            self.last_pad = now;
        } else if self.pad_active && now - self.last_pad > LIFT_GAP {
            // Fingers lifted: carry on at their speed.
            self.pad_active = false;
            if self.pad_vel.length() > FLING_SPEED {
                self.vel = self.pad_vel;
            }
            self.pad_vel = Vec2::ZERO;
        }

        if self.vel.length() < STOP_SPEED {
            self.vel = Vec2::ZERO;
            return self.pad_active;
        }
        // Distance covered this frame under exponential decay.
        let decay = (-FRICTION * dt).exp();
        let step = self.vel * (1.0 - decay) / FRICTION;
        self.vel *= decay;
        raw.events.push(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: step, modifiers: egui::Modifiers::NONE });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(k: &mut Kinetic, t: f64, events: Vec<Event>) -> Vec2 {
        let mut raw = egui::RawInput { time: Some(t), events, ..Default::default() };
        k.process(&mut raw, 1.0);
        raw.events
            .iter()
            .filter_map(|e| match e {
                Event::MouseWheel { delta, .. } => Some(*delta),
                _ => None,
            })
            .fold(Vec2::ZERO, |a, b| a + b)
    }

    #[test]
    fn a_wheel_notch_glides_about_one_notch() {
        let mut k = Kinetic::default();
        let notch = Event::MouseWheel { unit: MouseWheelUnit::Line, delta: Vec2::new(0.0, -1.0), modifiers: egui::Modifiers::NONE };
        let mut total = frame(&mut k, 0.0, vec![notch]);
        let mut t = 0.0;
        for _ in 0..300 {
            t += 1.0 / 60.0;
            total += frame(&mut k, t, vec![]);
        }
        assert!((total.y + NOTCH).abs() < NOTCH * 0.1, "glided {}", total.y);
    }

    #[test]
    fn a_click_stops_the_glide() {
        let mut k = Kinetic::default();
        let notch = Event::MouseWheel { unit: MouseWheelUnit::Line, delta: Vec2::new(0.0, -3.0), modifiers: egui::Modifiers::NONE };
        frame(&mut k, 0.0, vec![notch]);
        let click = Event::PointerButton { pos: egui::Pos2::ZERO, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE };
        frame(&mut k, 0.016, vec![click]);
        assert_eq!(frame(&mut k, 0.032, vec![]), Vec2::ZERO);
    }
}
