use ferrohop_level::{Class, Level};

use crate::env::{Body, Env, Pose};
use crate::{DT, STEPS};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Cube,
    Ship,
    Ball,
    Ufo,
    Wave,
    Robot,
    Spider,
    Swing,
}

/// Something worth showing, or that concerns more than one player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Orb(u32),
    Pad(u32),
    Portal(u32),
    Coin(u32),
    Brick(u32),
    Dual(bool),
    Mirror(bool),
    /// A trigger that reacts to being touched.
    Touch(u32),
    Land,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Action {
    /// Speed of the jump, and whether gravity turns before or after it.
    Orb(f32, Turn),
    Pad(f32, Turn),
    Mode(Mode),
    Gravity(f32),
    Mini(bool),
    Dual(bool),
    Mirror(bool),
    Speed(f32),
    Teleport,
    Coin,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Turn {
    No,
    Yes,
}

// Units per second. A block is 30 units.
pub(crate) const SPEED: f32 = 311.58;
/// A cube jumps a bit over two blocks high and lands 0.43 s later.
const JUMP: f32 = 603.7;
const GRAVITY: f32 = 2794.0;
const MAX_FALL: f32 = 810.0;

pub(crate) fn action(id: u32) -> Option<Action> {
    use Turn::{No, Yes};
    Some(match id {
        36 => Action::Orb(1.0, No),
        141 => Action::Orb(0.72, No),
        1333 => Action::Orb(1.38, No),
        84 => Action::Orb(-0.4, Yes),
        1022 => Action::Orb(1.0, Yes),
        1330 => Action::Orb(-1.3, No),
        35 => Action::Pad(1.43, No),
        140 => Action::Pad(0.93, No),
        1332 => Action::Pad(1.8, No),
        67 => Action::Pad(-0.7, Yes),
        12 => Action::Mode(Mode::Cube),
        13 => Action::Mode(Mode::Ship),
        47 => Action::Mode(Mode::Ball),
        111 => Action::Mode(Mode::Ufo),
        660 => Action::Mode(Mode::Wave),
        745 => Action::Mode(Mode::Robot),
        1331 => Action::Mode(Mode::Spider),
        1933 => Action::Mode(Mode::Swing),
        10 => Action::Gravity(1.0),
        11 => Action::Gravity(-1.0),
        99 => Action::Mini(false),
        101 => Action::Mini(true),
        286 => Action::Dual(true),
        287 => Action::Dual(false),
        45 => Action::Mirror(true),
        46 => Action::Mirror(false),
        200 => Action::Speed(251.16),
        201 => Action::Speed(SPEED),
        202 => Action::Speed(387.42),
        203 => Action::Speed(468.0),
        1334 => Action::Speed(576.0),
        747 => Action::Teleport,
        142 => Action::Coin,
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub x: f32,
    pub y: f32,
    pub vy: f32,
    pub speed: f32,
    pub mode: Mode,
    /// 1 if things fall down, -1 if they fall up.
    pub gravity: f32,
    pub mini: bool,
    pub grounded: bool,
    pub dead: bool,
    /// Degrees, clockwise.
    pub rotation: f32,
    pub floor: f32,
    pub ceiling: f32,
    /// A press that has not caused anything yet.
    queued: bool,
    /// Seconds a robot can still push itself up.
    boost: f32,
    /// Objects touched lately, so that they act only once.
    recent: [u32; 6],
}

impl Player {
    pub fn new(level: &Level) -> Self {
        let setting = |key: &str| level.settings.get(key).and_then(|v| v.parse::<u32>().ok());
        let flag = |key: &str| setting(key) == Some(1);
        let mut player = Self {
            x: 0.0,
            y: 15.0,
            vy: 0.0,
            speed: match setting("kA4") {
                Some(1) => 251.16,
                Some(2) => 387.42,
                Some(3) => 468.0,
                Some(4) => 576.0,
                _ => SPEED,
            },
            mode: Mode::Cube,
            gravity: if flag("kA11") { -1.0 } else { 1.0 },
            mini: flag("kA3"),
            grounded: true,
            dead: false,
            rotation: 0.0,
            floor: 0.0,
            ceiling: f32::INFINITY,
            queued: false,
            boost: 0.0,
            recent: [u32::MAX; 6],
        };
        let mode = match setting("kA2") {
            Some(1) => Mode::Ship,
            Some(2) => Mode::Ball,
            Some(3) => Mode::Ufo,
            Some(4) => Mode::Wave,
            Some(5) => Mode::Robot,
            Some(6) => Mode::Spider,
            Some(7) => Mode::Swing,
            _ => Mode::Cube,
        };
        player.enter(mode, 0.0);
        player
    }

    /// Half the size of the player.
    pub fn half(&self) -> f32 {
        match (self.mode, self.mini) {
            (Mode::Wave, false) => 5.0,
            (Mode::Wave, true) => 3.0,
            (_, false) => 15.0,
            (_, true) => 9.0,
        }
    }

    /// Whether a press has not caused anything yet.
    pub fn queued(&self) -> bool {
        self.queued
    }

    /// Seconds a robot can still push itself up.
    pub fn boost(&self) -> f32 {
        self.boost
    }

    pub fn press(&mut self) {
        self.queued = true;
    }

    fn enter(&mut self, mode: Mode, y: f32) {
        self.mode = mode;
        let height = match mode {
            Mode::Cube | Mode::Robot => {
                (self.floor, self.ceiling) = (0.0, f32::INFINITY);
                return;
            }
            Mode::Ball => 240.0,
            Mode::Spider => 270.0,
            _ => 300.0,
        };
        self.floor = ((y - height / 2.0) / 30.0).floor().max(0.0) * 30.0;
        self.ceiling = self.floor + height;
    }

    pub fn step(&mut self, env: &Env, held: bool, events: &mut Vec<Event>) {
        self.x += self.speed * DT;
        self.queued &= held;
        let was_grounded = self.grounded;
        self.fly(env, held);
        self.y += self.vy * DT;
        self.grounded = false;
        self.collide(env, events);
        if self.grounded && !was_grounded && self.mode != Mode::Wave {
            events.push(Event::Land);
        }
        if self.y > 4000.0 || self.y < -500.0 {
            self.dead = true;
        }
        self.turn();
    }

    fn fly(&mut self, env: &Env, held: bool) {
        let up = self.gravity;
        let size = if self.mini { 0.85 } else { 1.0 };
        // Speed and pull against gravity, so that both directions work alike.
        let mut v = self.vy * up;
        match self.mode {
            Mode::Cube => {
                if self.grounded && held {
                    v = JUMP * size;
                    self.queued = false;
                } else {
                    v = (v - GRAVITY * DT).max(-MAX_FALL);
                }
            }
            Mode::Robot => {
                if self.grounded && self.queued {
                    v = JUMP * 0.5 * size;
                    self.boost = 0.25;
                    self.queued = false;
                } else if held && self.boost > 0.0 {
                    self.boost -= DT;
                } else {
                    self.boost = 0.0;
                    v = (v - GRAVITY * 0.9 * DT).max(-MAX_FALL);
                }
            }
            Mode::Ship => {
                let pull = GRAVITY * if self.mini { 0.47 } else { 0.4 };
                let change = if held { pull } else { -pull * 0.8 };
                // Turning around is quicker than speeding up.
                let boost = if v * change < 0.0 { 1.25 } else { 1.0 };
                v = (v + change * boost * DT).clamp(-346.0 / size, 432.0 / size);
            }
            Mode::Ufo => {
                if self.queued {
                    v = v.max(0.0).max(if self.mini { 350.0 } else { 378.0 });
                    self.queued = false;
                } else {
                    v = (v - GRAVITY * 0.5 * DT).max(-346.0);
                }
            }
            Mode::Ball | Mode::Spider if self.grounded && self.queued => {
                self.queued = false;
                self.gravity = -up;
                if self.mode == Mode::Ball {
                    self.vy = -up * JUMP * -0.3;
                } else {
                    self.y = self.opposite(env);
                    self.vy = 0.0;
                }
                return;
            }
            Mode::Ball | Mode::Spider => v = (v - GRAVITY * 0.6 * DT).max(-MAX_FALL),
            Mode::Wave => {
                let slope = if self.mini { 2.0 } else { 1.0 };
                v = self.speed * slope * if held { 1.0 } else { -1.0 };
            }
            Mode::Swing => {
                if self.queued {
                    self.queued = false;
                    self.gravity = -up;
                    v = -v * 0.8;
                } else {
                    v = (v - GRAVITY * 0.4 * DT).clamp(-432.0, 432.0);
                }
            }
        }
        self.vy = v * self.gravity;
    }

    /// Where a spider lands on the other side.
    fn opposite(&self, env: &Env) -> f32 {
        let up = -self.gravity;
        let half = self.half();
        let mut best = if up > 0.0 { self.ceiling } else { self.floor };
        env.near(self.x, |_, body, pose| {
            if body.class == Some(Class::Solid) {
                let (w, h) = extent(body, pose);
                let near = pose.y - up * h;
                if (pose.x - self.x).abs() < w + half - 1.0 && (near - self.y) * up > 0.0 {
                    best = if up > 0.0 { best.min(near) } else { best.max(near) };
                }
            }
        });
        best - up * half
    }

    fn collide(&mut self, env: &Env, events: &mut Vec<Event>) {
        let start = self.x;
        let mut slopes = Vec::new();
        let mut touched = Vec::new();
        let mut hazard = false;
        if self.y - self.half() <= self.floor {
            self.stop(self.floor + self.half(), 1.0);
        }
        if self.y + self.half() >= self.ceiling {
            self.stop(self.ceiling - self.half(), -1.0);
        }
        env.near(start, |i, body, pose| {
            let half = self.half();
            let (w, h) = extent(body, pose);
            let (dx, dy) = ((pose.x - self.x).abs(), (pose.y - self.y).abs());
            if dx >= w + half || dy >= h + half {
                return;
            }
            match body.class {
                Some(Class::Solid) => self.hit_block(pose, h, dx < w + 4.5 && dy < h + 4.5),
                Some(Class::Slope) => slopes.push((body.scale, pose, w, h)),
                Some(Class::Hazard) => hazard = true,
                Some(Class::Saw) => hazard |= circle_hits(body.half.0, dx, dy, half),
                Some(Class::Brick) if self.recent.contains(&i) => {}
                Some(Class::Brick) => {
                    // Firm enough to stand on, but breaks from any other side.
                    let grounded = std::mem::take(&mut self.grounded);
                    self.hit_block(pose, h, false);
                    if !self.grounded {
                        self.grounded = grounded;
                        self.remember(i);
                        events.push(Event::Brick(i));
                    }
                }
                _ => touched.push((i, body.id, pose, body.value)),
            }
        });
        for (scale, pose, w, h) in slopes {
            self.hit_slope(scale, pose, w, h);
        }
        self.dead |= hazard;
        for (i, id, pose, value) in touched {
            self.touch(i, id, pose, value, events);
        }
    }

    /// Ends the fall or rise at `y`. `side` is 1 for a floor, -1 for a ceiling.
    fn stop(&mut self, y: f32, side: f32) {
        self.y = y;
        if self.vy * side <= 0.0 {
            self.vy = 0.0;
        }
        self.grounded |= side == self.gravity;
        self.boost = 0.0;
    }

    fn hit_block(&mut self, block: Pose, h: f32, deep: bool) {
        // How far the player may already be inside a block and still land on it.
        const TOLERANCE: f32 = 10.0;
        if self.mode == Mode::Wave {
            self.dead = true;
            return;
        }
        let half = self.half();
        for side in [self.gravity, -self.gravity] {
            let surface = block.y + side * h;
            let inside = (surface - (self.y - side * half)) * side;
            // Cubes and robots only land on their feet.
            let can = side == self.gravity || !matches!(self.mode, Mode::Cube | Mode::Robot);
            if can && (0.0..=TOLERANCE).contains(&inside) && self.vy * side <= 1.0 {
                self.stop(surface + side * half, side);
                return;
            }
        }
        self.dead |= deep;
    }

    fn hit_slope(&mut self, scale: (f32, f32), pose: Pose, w: f32, h: f32) {
        // As stored, slopes rise to the right and are solid below.
        let (sin, cos) = (-pose.rotation).to_radians().sin_cos();
        let steep = if (pose.rotation / 90.0).round() as i32 % 2 == 0 { (w, h) } else { (h, w) };
        let turn = |x: f32, y: f32| (x * cos - y * sin, x * sin + y * cos);
        let (sx, sy) = (scale.0.signum(), scale.1.signum());
        let along = turn(steep.0 * sx, steep.1 * sy);
        let normal = turn(-steep.1 * sx, steep.0 * sy);
        if along.0.abs() < 0.1 {
            return;
        }
        let slope = along.1 / along.0;
        let side = normal.1.signum();
        let x = self.x.clamp(pose.x - w, pose.x + w);
        let surface = pose.y + (x - pose.x) * slope;
        let half = self.half() * slope.hypot(1.0);
        let inside = (surface + side * half - self.y) * side;
        if inside <= 0.0 {
            return;
        }
        if self.mode == Mode::Wave {
            self.dead = true;
            return;
        }
        let feet = side == self.gravity;
        if !feet && matches!(self.mode, Mode::Cube | Mode::Robot) {
            self.dead |= inside > half;
            return;
        }
        let climb = slope * self.speed;
        if inside > half + 8.0 || (self.vy - climb) * side > 60.0 {
            return;
        }
        self.y = surface + side * half;
        self.vy = climb;
        self.grounded |= feet;
        self.boost = 0.0;
    }

    fn touch(&mut self, i: u32, id: u32, pose: Pose, value: f32, events: &mut Vec<Event>) {
        if self.recent.contains(&i) {
            return;
        }
        let Some(action) = action(id) else {
            events.push(Event::Touch(i));
            self.remember(i);
            return;
        };
        if let Action::Orb(..) = action
            && !self.queued
        {
            return;
        }
        self.remember(i);
        let size = if self.mini { 0.8 } else { 1.0 };
        let mode = match self.mode {
            Mode::Ball | Mode::Spider => match action {
                Action::Pad(..) => 0.6,
                _ => 0.7,
            },
            Mode::Ship | Mode::Ufo | Mode::Swing => 0.75,
            _ => 1.0,
        };
        match action {
            Action::Orb(v, turn) | Action::Pad(v, turn) => {
                if self.mode == Mode::Wave && turn == Turn::No {
                    return;
                }
                if turn == Turn::Yes {
                    // A blue pad only works from the side it is attached to.
                    self.gravity = -self.gravity;
                }
                self.vy = v * JUMP * size * mode * self.gravity;
                self.grounded = false;
                self.boost = 0.0;
                self.queued = false;
                events.push(match action {
                    Action::Orb(..) => Event::Orb(i),
                    _ => Event::Pad(i),
                });
                return;
            }
            Action::Mode(mode) => {
                if mode != self.mode {
                    self.vy *= 0.5;
                    self.queued = false;
                }
                self.enter(mode, pose.y);
            }
            Action::Gravity(gravity) => {
                if gravity != self.gravity {
                    self.gravity = gravity;
                    self.vy *= 0.5;
                    self.grounded = false;
                }
            }
            Action::Mini(mini) => self.mini = mini,
            Action::Dual(on) => {
                events.push(Event::Dual(on));
                if on && self.ceiling.is_infinite() {
                    self.floor = ((pose.y - 150.0) / 30.0).floor().max(0.0) * 30.0;
                    self.ceiling = self.floor + 300.0;
                } else if !on {
                    self.enter(self.mode, pose.y);
                }
            }
            Action::Mirror(on) => events.push(Event::Mirror(on)),
            Action::Speed(speed) => self.speed = speed,
            Action::Teleport => self.y = pose.y + value,
            Action::Coin => {
                events.push(Event::Coin(i));
                return;
            }
        }
        events.push(Event::Portal(i));
    }

    fn remember(&mut self, i: u32) {
        self.recent.rotate_right(1);
        self.recent[0] = i;
    }

    /// Rotation is only for show.
    fn turn(&mut self) {
        let up = self.gravity;
        let toward = |from: f32, to: f32, by: f32| {
            let way = (to - from + 180.0).rem_euclid(360.0) - 180.0;
            from + way.clamp(-by, by)
        };
        let steps = STEPS as f32;
        self.rotation = match self.mode {
            Mode::Cube if self.grounded => {
                let flat = (self.rotation / 90.0).round() * 90.0;
                toward(self.rotation, flat, 1800.0 / steps)
            }
            Mode::Cube => self.rotation + up * 415.0 / steps,
            Mode::Ball => self.rotation + up * self.speed * 1.9 / steps,
            Mode::Robot | Mode::Spider => 0.0,
            Mode::Ufo => toward(self.rotation, -self.vy * 0.03, 400.0 / steps),
            _ => {
                let angle = -(self.vy).atan2(self.speed).to_degrees();
                toward(self.rotation, angle, 900.0 / steps)
            }
        }
        .rem_euclid(360.0);
    }

    /// Whether the player already is what the portal `id` would make of it.
    pub(crate) fn went_through(&self, id: u32) -> bool {
        match action(id) {
            Some(Action::Mode(mode)) => self.mode == mode,
            Some(Action::Mini(mini)) => self.mini == mini,
            _ => true,
        }
    }

    /// Whether two players will behave alike, for the bot.
    pub(crate) fn key(&self) -> (i32, i32, Mode, i8, bool, bool, bool, u32) {
        (
            (self.y * 0.5) as i32,
            (self.vy / 24.0) as i32,
            self.mode,
            self.gravity as i8,
            self.mini,
            self.grounded,
            self.queued,
            self.recent[0],
        )
    }
}

/// Half width and height of the area an object covers once it is rotated.
pub(crate) fn extent(body: &Body, pose: Pose) -> (f32, f32) {
    let (w, h) = body.half;
    if pose.rotation == 0.0 || body.class == Some(Class::Saw) {
        return (w, h);
    }
    let (sin, cos) = pose.rotation.to_radians().sin_cos();
    (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs())
}

fn circle_hits(radius: f32, dx: f32, dy: f32, half: f32) -> bool {
    (dx - half).max(0.0).hypot((dy - half).max(0.0)) < radius
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Game;

    fn play(level: &str, seconds: f32, held: impl Fn(f32) -> bool) -> (Game, f32) {
        let mut game = Game::new(&Level::parse(level));
        let (mut last, mut top) = (false, 0.0f32);
        for i in 0..(seconds * STEPS as f32) as u32 {
            let now = held(i as f32 * DT);
            if now && !last {
                game.press();
            }
            last = now;
            game.step(now);
            top = top.max(game.player.y);
        }
        (game, top)
    }

    #[test]
    fn cube_jumps_two_blocks_high_and_lands() {
        let (game, top) = play(";1,1,2,3000,3,900;", 0.5, |t| t < 0.1);
        assert!((60.0..70.0).contains(&(top - 15.0)), "jumped to {top}");
        assert!(game.player.grounded && game.player.y == 15.0);
    }

    #[test]
    fn lands_on_blocks_but_dies_on_walls_and_spikes() {
        let jump = |t: f32| (0.2..0.25).contains(&t);
        let block = ";1,1,2,200,3,15;1,1,2,3000,3,900;";
        assert!(!play(block, 0.55, jump).0.dead());
        assert!(play(block, 0.9, |_| false).0.dead());
        assert!(play(";1,8,2,200,3,15;1,1,2,3000,3,900;", 0.9, |_| false).0.dead());
        assert!(!play(";1,8,2,150,3,15;1,1,2,3000,3,900;", 0.9, jump).0.dead());
    }

    #[test]
    fn slopes_lead_up() {
        let level =
            ";1,289,2,195,3,15;1,1,2,225,3,15;1,1,2,255,3,15;1,1,2,285,3,15;1,1,2,3000,3,900;";
        let (game, _) = play(level, 0.94, |_| false);
        assert!(!game.dead() && game.player.y == 45.0, "{:?}", game.player);
    }

    #[test]
    fn every_mode_stays_in_its_room() {
        for id in [12, 13, 47, 111, 660, 745, 1331, 1933] {
            let level = format!(";1,{id},2,100,3,60;1,1,2,30000,3,3900;");
            let (game, _) = play(&level, 5.0, |t| t % 0.5 < 0.25);
            assert!(!game.dead(), "portal {id}: {:?}", game.player);
        }
    }

    #[test]
    fn orbs_need_a_new_press() {
        let level = ";1,36,2,200,3,70;1,1,2,3000,3,900;";
        let high = |held: fn(f32) -> bool| play(level, 1.0, held).1;
        assert!(high(|t| (0.45..0.5).contains(&t) || (0.6..0.7).contains(&t)) > 85.0);
        assert!(high(|t| (0.45..0.85).contains(&t)) < 85.0);
    }
}
