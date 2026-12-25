//! What a learning player gets to see: a coarse picture of the things nearby
//! and a few numbers about itself. No pixels, no position in the level.

use ferrohop_level::Class;

use crate::env::{Body, Env, Pose};
use crate::player::{Action, Player, Turn, action, extent};

/// Side of a cell in level units, half a block.
pub const CELL: f32 = 15.0;
pub const COLUMNS: usize = 30;
pub const ROWS: usize = 32;
/// Columns behind the player.
pub const BEHIND: usize = 3;
pub const CHANNELS: usize = 10;
pub const PICTURE: usize = CHANNELS * ROWS * COLUMNS;
pub const NUMBERS: usize = 21;

pub const SOLID: usize = 0;
pub const HAZARD: usize = 1;
/// Orbs and pads by their strength: weak, normal, strong. They look much alike
/// but lead to very different places.
pub const ORBS: [usize; 3] = [2, 3, 4];
pub const PADS: [usize; 3] = [5, 6, 7];
/// Whatever turns gravity around.
pub const GRAVITY: usize = 8;
pub const PORTAL: usize = 9;

/// Fills `out` with one byte per channel, row and column. Row 0 is at the head
/// side of the player, so everything looks the same with gravity turned around.
pub fn picture(env: &Env, player: &Player, out: &mut [u8]) {
    assert_eq!(out.len(), PICTURE);
    out.fill(0);
    let left = player.x - BEHIND as f32 * CELL;
    let right = left + COLUMNS as f32 * CELL;
    let mut canvas = Canvas { out, left, y: player.y, up: player.gravity };
    let far = 1e5;
    canvas.fill(SOLID, (left, right), (player.floor - far, player.floor), 1.0);
    if player.ceiling.is_finite() {
        canvas.fill(SOLID, (left, right), (player.ceiling, player.ceiling + far), 1.0);
    }
    env.window(left, right, |body, pose| {
        let (w, h) = extent(body, pose);
        let (xs, ys) = ((pose.x - w, pose.x + w), (pose.y - h, pose.y + h));
        match body.class {
            Some(Class::Solid | Class::Brick) => canvas.fill(SOLID, xs, ys, 1.0),
            Some(Class::Slope) => canvas.slope(body, pose, (w, h)),
            Some(Class::Hazard | Class::Saw) => canvas.fill(HAZARD, xs, ys, 1.0),
            _ => {
                let (channel, strength) = match action(body.id) {
                    Some(Action::Orb(v, turn)) => {
                        if turn == Turn::Yes {
                            canvas.fill(GRAVITY, xs, ys, 1.0);
                        }
                        (ORBS[usize::from(v > 0.9) + usize::from(v > 1.2)], 1.0)
                    }
                    Some(Action::Pad(v, turn)) => {
                        if turn == Turn::Yes {
                            canvas.fill(GRAVITY, xs, ys, 1.0);
                        }
                        (PADS[usize::from(v > 1.2) + usize::from(v > 1.6)], 1.0)
                    }
                    Some(Action::Gravity(g)) if g != player.gravity => (GRAVITY, 0.6),
                    Some(Action::Mode(mode)) => (PORTAL, 0.3 + 0.08 * mode as u8 as f32),
                    Some(Action::Mini(_) | Action::Speed(_) | Action::Teleport) => (PORTAL, 0.2),
                    Some(Action::Dual(_)) => (PORTAL, 1.0),
                    _ => return,
                };
                canvas.fill(channel, xs, ys, strength);
            }
        }
    });
}

struct Canvas<'a> {
    out: &'a mut [u8],
    left: f32,
    y: f32,
    up: f32,
}

impl Canvas<'_> {
    /// Marks an area. Cells that are only partly covered get smaller values,
    /// so the exact position of an edge is not lost.
    fn fill(&mut self, channel: usize, xs: (f32, f32), ys: (f32, f32), strength: f32) {
        let x = ((xs.0 - self.left) / CELL, (xs.1 - self.left) / CELL);
        let middle = ROWS as f32 / 2.0;
        let (a, b) = ((self.y - ys.0) * self.up / CELL, (self.y - ys.1) * self.up / CELL);
        let y = (a.min(b) + middle, a.max(b) + middle);
        let cells = |(from, to): (f32, f32), count: usize| {
            from.max(0.0).floor() as usize..(to.max(0.0).ceil() as usize).min(count)
        };
        for row in cells(y, ROWS) {
            let high = y.1.min(row as f32 + 1.0) - y.0.max(row as f32);
            for column in cells(x, COLUMNS) {
                let wide = x.1.min(column as f32 + 1.0) - x.0.max(column as f32);
                if wide * high > 0.0 {
                    let value = (0.25 + 0.75 * wide * high) * strength.clamp(0.0, 1.0);
                    self.put(channel, row, column, value);
                }
            }
        }
    }

    fn put(&mut self, channel: usize, row: usize, column: usize, value: f32) {
        let cell = &mut self.out[(channel * ROWS + row) * COLUMNS + column];
        *cell = (*cell).max((value * 255.0) as u8);
    }

    /// Marks what is on the solid side of the surface.
    fn slope(&mut self, body: &Body, pose: Pose, (w, h): (f32, f32)) {
        let (sin, cos) = (-pose.rotation).to_radians().sin_cos();
        let (sx, sy) = (body.scale.0.signum(), body.scale.1.signum());
        let turned = (pose.rotation / 90.0).round() as i32 % 2 != 0;
        let (hw, hh) = if turned { (h * sx, w * sy) } else { (w * sx, h * sy) };
        let along = (hw * cos - hh * sin, hw * sin + hh * cos);
        // As stored, slopes are solid below the surface.
        let solid_below = -hh.abs() * sx * sin + hw.abs() * sy * cos >= 0.0;
        if along.0.abs() < 0.1 {
            return self.fill(SOLID, (pose.x - w, pose.x + w), (pose.y - h, pose.y + h), 1.0);
        }
        let (from, to) = (pose.x - w, pose.x + w);
        for column in 0..COLUMNS {
            // The part of the slope within this column.
            let start = (self.left + column as f32 * CELL).max(from);
            let end = (self.left + (column + 1) as f32 * CELL).min(to);
            if start < end {
                let surface = pose.y + ((start + end) / 2.0 - pose.x) * along.1 / along.0;
                let ys = if solid_below { (pose.y - h, surface) } else { (surface, pose.y + h) };
                self.fill(SOLID, (start, end), ys, 1.0);
            }
        }
    }
}

/// Numbers about the player itself, all roughly between -1 and 1.
pub fn numbers(player: &Player, dual: Option<&Player>, held: bool, out: &mut [f32]) {
    assert_eq!(out.len(), NUMBERS);
    out.fill(0.0);
    let up = player.gravity;
    let flag = |b: bool| f32::from(u8::from(b));
    let room = |d: f32| (d / 300.0).clamp(0.0, 1.0);
    let (below, above) = (room(player.y - player.floor), room(player.ceiling - player.y));
    out[0] = player.vy * up / 600.0;
    out[1] = player.speed / crate::player::SPEED - 1.0;
    out[2] = flag(player.grounded);
    out[3] = flag(player.queued());
    out[4] = flag(held);
    out[5] = player.boost() * 4.0;
    out[6] = flag(player.mini);
    (out[7], out[8]) = if up > 0.0 { (below, above) } else { (above, below) };
    out[9 + player.mode as usize] = 1.0;
    if let Some(dual) = dual {
        out[17] = 1.0;
        out[18] = ((dual.y - player.y) * up / 150.0).clamp(-2.0, 2.0);
        out[19] = dual.vy * up / 600.0;
        out[20] = dual.gravity * up;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Game;
    use ferrohop_level::Level;

    fn look(level: &str) -> (Game, Vec<u8>) {
        let game = Game::new(&Level::parse(level));
        let mut out = vec![0; PICTURE];
        picture(&game.env, &game.player, &mut out);
        (game, out)
    }

    fn at(p: &[u8], channel: usize, row: usize, column: usize) -> u8 {
        p[(channel * ROWS + row) * COLUMNS + column]
    }

    #[test]
    fn shows_ground_blocks_and_spikes() {
        // The player is at 0, 15, so the ground starts one cell below it.
        let (_, p) = look(";1,1,2,60,3,15;1,8,2,120,3,15;1,1,2,3000,3,900;");
        let half = ROWS / 2;
        assert_eq!(at(&p, SOLID, half + 1, 0), 255);
        assert_eq!(at(&p, SOLID, half, 0), 0);
        assert_eq!(at(&p, SOLID, half, BEHIND + 3), 255);
        // Only the middle of a spike is dangerous.
        assert!(at(&p, HAZARD, half, BEHIND + 7) > 0);
        assert_eq!(at(&p, HAZARD, half, BEHIND + 3), 0);
    }

    #[test]
    fn looks_the_same_upside_down() {
        let (mut game, p) = look(";1,1,2,60,3,15;1,8,2,120,3,45;1,1,2,3000,3,900;");
        let level = ";1,1,2,60,3,285;1,8,2,120,3,255;1,1,2,3000,3,900;";
        let other = Game::new(&Level::parse(level));
        game.player.gravity = -1.0;
        game.player.y = 285.0;
        (game.player.floor, game.player.ceiling) = (-1e4, 300.0);
        let mut turned = vec![0; PICTURE];
        picture(&other.env, &game.player, &mut turned);
        assert!(p == turned);
    }

    #[test]
    fn tells_weak_and_strong_pads_apart() {
        for (id, channel) in [(140, PADS[0]), (35, PADS[1]), (1332, PADS[2])] {
            let (_, p) = look(&format!(";1,{id},2,90,3,2;1,1,2,3000,3,900;"));
            let sum = |c: usize| {
                p[c * ROWS * COLUMNS..][..ROWS * COLUMNS].iter().map(|v| u32::from(*v)).sum::<u32>()
            };
            assert!(sum(channel) > 0);
            assert_eq!(PADS.iter().map(|&c| sum(c)).sum::<u32>(), sum(channel));
        }
    }

    #[test]
    fn slopes_are_solid_below() {
        let (_, p) = look(";1,289,2,75,3,15;1,1,2,3000,3,900;");
        let half = ROWS / 2;
        // Rises to the right: the upper left stays free, the lower right is full.
        assert_eq!(at(&p, SOLID, half - 1, BEHIND + 4), 0);
        assert_eq!(at(&p, SOLID, half, BEHIND + 5), 255);
    }
}
