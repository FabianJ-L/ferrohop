//! Turns text, icons and boxes into sprites.

use ferrohop_game::{Mode, PLAYER_COLORS, Player};
use ferrohop_render::{Assets, Sprite};

pub const WHITE: [f32; 4] = [1.0; 4];
pub const GREY: [f32; 4] = [0.65, 0.7, 0.8, 1.0];
pub const YELLOW: [f32; 4] = [1.0, 0.85, 0.2, 1.0];
pub const GREEN: [f32; 4] = [0.45, 1.0, 0.35, 1.0];

/// Sprites that are drawn on top of each other in the order they were added.
pub struct Painter<'a> {
    pub assets: &'a Assets,
    pub sprites: Vec<Sprite>,
    /// First and second colour of the icons, and how opaque they are.
    pub colors: [[f32; 3]; 2],
    pub opacity: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Middle,
    Right,
}

impl<'a> Painter<'a> {
    pub fn new(assets: &'a Assets) -> Self {
        Self { assets, sprites: Vec::new(), colors: PLAYER_COLORS, opacity: 1.0 }
    }

    /// Writes a line of the given height around `y`.
    pub fn text(
        &mut self,
        text: &str,
        (x, y): (f32, f32),
        height: f32,
        align: Align,
        color: [f32; 4],
    ) {
        let scale = height / 32.0;
        let (glyphs, width) = self.assets.text(text);
        let start = match align {
            Align::Left => x,
            Align::Middle => x - width * scale / 2.0,
            Align::Right => x - width * scale,
        };
        self.sprites.extend(glyphs.iter().map(|(frame, left, middle)| {
            let place = (start + (left + frame.size.0 / 2.0) * scale, y + middle * scale);
            Sprite::new(frame, place, (scale, scale), 0.0, color)
        }));
    }

    pub fn has(&self, name: &str) -> bool {
        self.assets.frame(name).is_some()
    }

    /// Draws a named graphic stretched to a size, if there is one.
    pub fn stretched(
        &mut self,
        name: &str,
        place: (f32, f32),
        (width, height): (f32, f32),
        rotation: f32,
        color: [f32; 4],
    ) {
        if let Some(frame) = self.assets.frame(name) {
            let scale = (width / frame.size.0, height / frame.size.1);
            self.sprites.push(Sprite::new(frame, place, scale, rotation, color));
        }
    }

    pub fn rect(&mut self, place: (f32, f32), size: (f32, f32), color: [f32; 4]) {
        self.stretched("@", place, size, 0.0, color);
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: [f32; 4]) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let angle = -dy.atan2(dx).to_degrees();
        self.stretched("@", middle, (dx.hypot(dy) + width / 2.0, width), angle, color);
    }

    /// Icon in the two colours of the player.
    fn icon(
        &mut self,
        name: &str,
        place: (f32, f32),
        scale: (f32, f32),
        rotation: f32,
        swap: bool,
    ) {
        let opacity = self.opacity;
        let [first, second] = self.colors.map(|[r, g, b]| [r, g, b, opacity]);
        let (first, second) = if swap { (second, first) } else { (first, second) };
        for (part, color) in [
            ("_3", [1.0, 1.0, 1.0, 0.6 * opacity]),
            ("_2", second),
            ("", first),
            ("_extra", [1.0, 1.0, 1.0, opacity]),
        ] {
            if let Some(frame) = self.assets.frame(&format!("{name}{part}")) {
                self.sprites.push(Sprite::new(frame, place, scale, rotation, color));
            }
        }
    }

    pub fn player(&mut self, p: &Player, (x, y): (f32, f32), time: f32, swap: bool) {
        let size = if p.mini { 0.6 } else { 1.0 };
        if !self.assets.is_original() {
            let ([r, g, b], opacity) = (self.colors[usize::from(swap)], self.opacity);
            let side = 30.0 * size * if p.mode == Mode::Wave { 0.4 } else { 1.0 };
            self.stretched(
                "#block",
                (x, y),
                (32.0 / 30.0 * side, 32.0 / 30.0 * side),
                p.rotation,
                [r, g, b, opacity],
            );
            // Our own look: a nut, darker than the cube around it.
            let dark = [r * 0.25, g * 0.25, b * 0.25, opacity];
            for (name, part) in [("#frame", 1.07), ("#orb", 0.6)] {
                self.stretched(name, (x, y), (side * part, side * part), p.rotation, dark);
            }
            let light = [r, g, b, opacity];
            self.stretched("#block", (x, y), (side * 0.27, side * 0.27), p.rotation + 45.0, light);
            return;
        }
        let up = p.gravity;
        let (sin, cos) = p.rotation.to_radians().sin_cos();
        // Place given relative to an upright player.
        let at = |dx: f32, dy: f32| {
            let (dx, dy) = (dx * size, dy * size * up);
            (x + cos * dx + sin * dy, y - sin * dx + cos * dy)
        };
        let scale = |s: f32| (s * size, s * size * up);
        match p.mode {
            Mode::Cube => self.icon("player_01", (x, y), scale(1.0), p.rotation, swap),
            Mode::Ship => {
                self.icon("player_01", at(0.0, 6.0), scale(0.55), p.rotation, swap);
                self.icon("ship_01", at(0.0, -5.0), scale(1.0), p.rotation, swap);
            }
            Mode::Ball => self.icon("player_ball_01", (x, y), scale(1.0), p.rotation, swap),
            Mode::Ufo => {
                self.icon("player_01", at(0.0, 6.0), scale(0.55), p.rotation, swap);
                self.icon("bird_01", at(0.0, -4.0), scale(1.0), p.rotation, swap);
            }
            Mode::Wave => self.icon("dart_01", (x, y), scale(1.0), p.rotation, swap),
            Mode::Swing => self.icon("swing_01", (x, y), scale(1.0), p.rotation, swap),
            Mode::Robot => {
                let step = if p.grounded { (time * 14.0).sin() } else { 0.6 };
                for (side, dx) in [(-1.0, -4.0), (1.0, 3.0)] {
                    let swing = step * side;
                    let leg = 35.0 * swing * up;
                    self.icon("robot_01_02", at(dx - 1.0, -4.0), scale(1.0), leg, swap);
                    self.icon(
                        "robot_01_03",
                        at(dx - 1.0 - swing * 3.0, -8.0),
                        scale(1.0),
                        -leg,
                        swap,
                    );
                    let lift = (swing * 2.0).max(0.0);
                    self.icon(
                        "robot_01_04",
                        at(dx - swing * 5.0, -12.5 + lift),
                        scale(1.0),
                        0.0,
                        swap,
                    );
                }
                self.icon("robot_01_01", at(0.0, 3.0), scale(1.0), 0.0, swap);
            }
            Mode::Spider => {
                let step = if p.grounded { time * 18.0 } else { 0.0 };
                for (i, dx) in [-11.0, -4.0, 6.0, 12.0].into_iter().enumerate() {
                    let phase = step + i as f32 * 1.9;
                    let place = at(dx + phase.cos() * 2.5, -9.0 + phase.sin().max(0.0) * 3.0);
                    let name = if i == 3 { "spider_01_02" } else { "spider_01_03" };
                    self.icon(name, place, scale(1.0), phase.cos() * 12.0 * up, swap);
                }
                self.icon("spider_01_01", at(0.0, 1.0), scale(1.0), 0.0, swap);
            }
        }
    }
}
