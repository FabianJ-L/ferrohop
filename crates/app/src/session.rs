//! One level being played: attempts, checkpoints, camera and effects.

use ferrohop_game::{DT, Event, Game, Mode, PLAYER_COLORS, Player, STEPS};
use ferrohop_level::Level;
use ferrohop_render::{Assets, Camera, Error, Offscreen, Renderer, Sprite, VIEW_HEIGHT, View};

use crate::draw::{Align, GREEN, Painter, WHITE, YELLOW};

/// How far the player is left of the middle of the screen.
const LEAD: f32 = 95.0;
/// Lowest position of the camera, with some ground visible.
const LOWEST: f32 = 70.0;
const RESTART_AFTER: f32 = 0.9;
const MAX_PARTICLES: usize = 600;

struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    age: f32,
    life: f32,
    size: f32,
    color: [f32; 3],
    /// Growing ring instead of a falling square.
    ring: bool,
}

pub struct Session {
    fresh: Game,
    pub game: Game,
    pub name: String,
    /// Seconds into the song where the level starts.
    pub song_start: f64,
    /// Shown at the start, unless it is 0.
    pub attempt: u32,
    pub practice: bool,
    pub paused: bool,
    pub coins: u32,
    checkpoints: Vec<(Game, u32)>,
    held: bool,
    camera: Camera,
    start_x: f32,
    mirrored: bool,
    /// Time that has passed but is too short for a step.
    rest: f32,
    dead_for: f32,
    clock: f32,
    particles: Vec<Particle>,
    trail: Vec<(f32, f32)>,
    random: u32,
}

impl Session {
    pub fn new(level: &Level, name: String) -> Self {
        let game = Game::new(level);
        let song_start = level.settings.get("kA13").and_then(|v| v.parse().ok()).unwrap_or(0.0);
        let mut new = Self {
            fresh: game.clone(),
            game,
            name,
            song_start: if f64::is_finite(song_start) { song_start.max(0.0) } else { 0.0 },
            attempt: 1,
            practice: false,
            paused: false,
            coins: 0,
            checkpoints: Vec::new(),
            held: false,
            camera: Camera { x: LEAD, y: LOWEST },
            start_x: 0.0,
            mirrored: false,
            rest: 0.0,
            dead_for: 0.0,
            clock: 0.0,
            particles: Vec::new(),
            trail: Vec::new(),
            random: 1,
        };
        new.camera.y = new.wanted_height();
        new
    }

    pub fn song_position(&self) -> f64 {
        self.song_start + self.game.time
    }

    pub fn percent(&self) -> u32 {
        // Only a finished level shows 100.
        if self.game.finished { 100 } else { ((self.game.progress() * 100.0) as u32).min(99) }
    }

    pub fn hold(&mut self, held: bool) {
        if held && !self.held && !self.paused {
            self.game.press();
        }
        self.held = held;
    }

    /// Starts again, in practice mode from the last checkpoint.
    pub fn restart(&mut self) {
        let last = self.checkpoints.last().filter(|_| self.practice);
        (self.game, self.coins) = last.cloned().unwrap_or_else(|| (self.fresh.clone(), 0));
        self.attempt += 1;
        self.dead_for = 0.0;
        self.rest = 0.0;
        self.start_x = self.game.player.x;
        self.mirrored = false;
        self.trail.clear();
        self.particles.clear();
        self.camera = Camera { x: self.game.player.x + LEAD, y: self.wanted_height() };
        if self.held {
            self.game.press();
        }
    }

    pub fn set_practice(&mut self, on: bool) {
        self.practice = on;
        self.checkpoints.clear();
        self.restart();
    }

    pub fn add_checkpoint(&mut self) {
        if self.practice && !self.game.dead() && !self.game.finished {
            self.checkpoints.push((self.game.clone(), self.coins));
        }
    }

    pub fn remove_checkpoint(&mut self) {
        self.checkpoints.pop();
    }

    /// Advances by `time` seconds. Returns whether a new attempt has started.
    pub fn advance(&mut self, time: f32) -> bool {
        if self.paused {
            return false;
        }
        self.clock += time;
        self.move_particles(time);
        if self.game.dead() {
            self.dead_for += time;
            if self.dead_for > RESTART_AFTER {
                self.restart();
                return true;
            }
            return false;
        }
        self.rest += time;
        while self.rest >= DT && !self.game.dead() && !self.game.finished {
            self.rest -= DT;
            self.game.step(self.held);
            self.effects();
        }
        if self.game.dead() {
            self.crash();
        }
        if self.game.finished {
            self.rest = 0.0;
        }
        self.follow(time);
        false
    }

    /// One step of the game, for recordings that must not depend on rounding.
    pub fn tick(&mut self) {
        if self.game.dead() || self.game.finished {
            return;
        }
        self.game.step(self.held);
        self.effects();
        if self.game.dead() {
            self.crash();
        }
    }

    /// Moves everything but the game itself, to be used with [`Self::tick`].
    pub fn flow(&mut self, time: f32) {
        self.clock += time;
        self.move_particles(time);
        self.follow(time);
    }

    fn crash(&mut self) {
        let p = self.game.player.clone();
        self.burst(p.x, p.y, 40);
        self.ring(p.x, p.y, 1.0, PLAYER_COLORS[0]);
    }

    fn follow(&mut self, time: f32) {
        self.camera.x = self.game.player.x + self.rest * self.game.player.speed + LEAD;
        let way = self.wanted_height() - self.camera.y;
        self.camera.y += way * (1.0 - (-time * 6.0).exp());
    }

    fn wanted_height(&self) -> f32 {
        let p = &self.game.player;
        if p.ceiling.is_finite() {
            ((p.floor + p.ceiling) / 2.0).max(LOWEST)
        } else {
            // Stay calm during small jumps.
            let y = self.camera.y;
            if p.y > y + 30.0 {
                p.y - 30.0
            } else if p.y < y - 40.0 {
                (p.y + 40.0).max(LOWEST)
            } else {
                y.max(LOWEST)
            }
        }
    }

    fn effects(&mut self) {
        for event in std::mem::take(&mut self.game.events) {
            match event {
                Event::Orb(i) | Event::Pad(i) | Event::Portal(i) => {
                    let pose = self.game.env.pose(i);
                    let color = match event {
                        Event::Portal(_) => [1.0; 3],
                        _ => [1.0, 0.9, 0.3],
                    };
                    self.ring(pose.x, pose.y, 0.35, color);
                }
                Event::Coin(i) => {
                    self.coins += 1;
                    let pose = self.game.env.pose(i);
                    self.ring(pose.x, pose.y, 0.6, [1.0, 0.8, 0.2]);
                }
                Event::Brick(i) => {
                    let pose = self.game.env.pose(i);
                    self.burst(pose.x, pose.y, 8);
                }
                Event::Mirror(on) => self.mirrored = on,
                Event::Land => {
                    let p = self.game.player.clone();
                    self.burst(p.x, p.y - p.gravity * p.half(), 3);
                }
                Event::Dual(_) | Event::Touch(_) => {}
            }
        }
        let p = &self.game.player;
        let (x, y, gravity, half) = (p.x, p.y, p.gravity, p.half());
        if p.mode == Mode::Wave {
            // Only corners are needed to draw the trail.
            match self.trail[..] {
                [.., a, b] if ((b.1 - a.1) * (x - b.0) - (y - b.1) * (b.0 - a.0)).abs() < 0.5 => {
                    let last = self.trail.len() - 1;
                    self.trail[last] = (x, y);
                }
                _ => self.trail.push((x, y)),
            }
            if self.trail.len() > 200 {
                self.trail.remove(0);
            }
        } else {
            self.trail.clear();
            let rate = if p.grounded || p.mode == Mode::Ship { STEPS / 30 } else { STEPS };
            let (vx, color) = (p.speed * 0.6, PLAYER_COLORS[0]);
            if self.next_random(rate as f32) < 1.0 {
                let up = self.next_random(60.0) * gravity;
                self.particles.push(Particle {
                    x: x - half,
                    y: y - gravity * (half - 2.0),
                    vx,
                    vy: up,
                    age: 0.0,
                    life: 0.4,
                    size: 3.0,
                    color,
                    ring: false,
                });
            }
        }
    }

    /// Random number from 0 to `limit`, good enough for sparks.
    fn next_random(&mut self, limit: f32) -> f32 {
        self.random = self.random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.random >> 8) as f32 / (1 << 24) as f32 * limit
    }

    pub fn burst(&mut self, x: f32, y: f32, count: usize) {
        for _ in 0..count {
            let angle = self.next_random(std::f32::consts::TAU);
            let speed = 40.0 + self.next_random(200.0);
            let life = 0.3 + self.next_random(0.5);
            let color = PLAYER_COLORS[(self.next_random(2.0) as usize).min(1)];
            let (vy, vx) = angle.sin_cos();
            let size = 2.0 + self.next_random(4.0);
            let (vx, vy) = (vx * speed, vy * speed);
            self.particles.push(Particle {
                x,
                y,
                vx,
                vy,
                age: 0.0,
                life,
                size,
                color,
                ring: false,
            });
        }
    }

    fn ring(&mut self, x: f32, y: f32, life: f32, color: [f32; 3]) {
        let (vx, vy) = (0.0, 0.0);
        self.particles.push(Particle {
            x,
            y,
            vx,
            vy,
            age: 0.0,
            life,
            size: 90.0,
            color,
            ring: true,
        });
    }

    fn move_particles(&mut self, time: f32) {
        for p in &mut self.particles {
            p.age += time;
            p.x += p.vx * time;
            p.y += p.vy * time;
        }
        self.particles.retain(|p| p.age < p.life);
        let extra = self.particles.len().saturating_sub(MAX_PARTICLES);
        self.particles.drain(..extra);
    }

    fn draw_world(&self, out: &mut Painter) {
        let ahead = if self.game.dead() { 0.0 } else { self.rest };
        for pair in self.trail.windows(2) {
            let [r, g, b] = PLAYER_COLORS[1];
            out.line(pair[0], pair[1], 7.0, [r, g, b, 0.9]);
            out.line(pair[0], pair[1], 3.0, WHITE);
        }
        for (game, _) in &self.checkpoints {
            let p = &game.player;
            out.stretched("#spike", (p.x, p.y), (14.0, 14.0), 0.0, GREEN);
            out.stretched("#spike", (p.x, p.y - 12.0), (14.0, 14.0), 180.0, GREEN);
        }
        for p in &self.particles {
            let left = 1.0 - p.age / p.life;
            let color = [p.color[0], p.color[1], p.color[2], left];
            if p.ring {
                let size = p.size * (1.3 - left);
                out.stretched("#ring", (p.x, p.y), (size, size), 0.0, color);
            } else {
                out.rect((p.x, p.y), (p.size, p.size), color);
            }
        }
        if !self.game.dead() {
            let draw = |out: &mut Painter, p: &Player, swap| {
                let place = (p.x + p.speed * ahead, p.y + p.vy * ahead);
                out.player(p, place, self.clock, swap);
            };
            if let Some(dual) = &self.game.dual {
                draw(out, dual, true);
            }
            draw(out, &self.game.player, false);
        }
        if self.attempt == 0 {
            return;
        }
        let label = match self.practice {
            true => format!("Practice {}", self.attempt),
            false => format!("Attempt {}", self.attempt),
        };
        out.text(&label, (self.start_x + 130.0, 200.0), 30.0, Align::Middle, WHITE);
    }

    fn draw_front(&self, out: &mut Painter, aspect: f32) {
        let Camera { x, y } = self.camera;
        let (half_w, top) = (VIEW_HEIGHT / 2.0 * aspect, y + VIEW_HEIGHT / 2.0);
        let width = 180.0;
        let done = if self.game.finished { 1.0 } else { self.game.progress() };
        out.rect((x, top - 9.0), (width + 3.0, 8.0), [0.0, 0.0, 0.0, 0.5]);
        let bar = [0.49, 1.0, 0.0, 0.95];
        out.rect((x - width / 2.0 * (1.0 - done), top - 9.0), (width * done, 5.0), bar);
        let percent = format!("{}%", self.percent());
        out.text(&percent, (x + width / 2.0 + 6.0, top - 9.0), 12.0, Align::Left, WHITE);
        for i in 0..self.coins {
            let place = (x - half_w + 14.0 + 16.0 * i as f32, top - 12.0);
            if out.has("secretCoin_01") {
                out.stretched("secretCoin_01", place, (16.0, 16.0), 0.0, WHITE);
            } else {
                out.stretched("#orb", place, (14.0, 14.0), 0.0, YELLOW);
            }
        }
        if self.game.finished {
            out.rect((x, y), (half_w * 2.0, 110.0), [0.0, 0.0, 0.0, 0.6]);
            let text = if self.practice { "Practice Complete!" } else { "Level Complete!" };
            out.text(text, (x, y + 18.0), 40.0, Align::Middle, YELLOW);
            out.text("Enter - menu    R - again", (x, y - 28.0), 16.0, Align::Middle, WHITE);
        } else if self.paused {
            out.rect((x, y), (half_w * 2.0, VIEW_HEIGHT), [0.0, 0.0, 0.0, 0.65]);
            out.text(&self.name, (x, y + 90.0), 32.0, Align::Middle, WHITE);
            let practice = if self.practice { "P - normal mode" } else { "P - practice mode" };
            for (i, line) in
                ["Esc - continue", "R - restart", practice, "Q - menu"].iter().enumerate()
            {
                let place = (x, y + 35.0 - 30.0 * i as f32);
                out.text(line, place, 20.0, Align::Middle, WHITE);
            }
        } else if self.practice {
            let place = (x, y - VIEW_HEIGHT / 2.0 + 14.0);
            out.text("Z - checkpoint    X - remove", place, 12.0, Align::Middle, GREEN);
        }
    }

    /// Calls `f` with everything needed to draw the current moment.
    pub fn with_view<T>(&self, assets: &Assets, aspect: f32, f: impl FnOnce(&View) -> T) -> T {
        let front = |out: &mut Painter, _| self.draw_front(out, aspect);
        self.with_extras(assets, |_| {}, front, f)
    }

    /// Like [`Self::with_view`], but `behind` draws below the player and `front`
    /// replaces everything on top of the level.
    pub fn with_extras<T>(
        &self,
        assets: &Assets,
        behind: impl FnOnce(&mut Painter),
        draw_front: impl FnOnce(&mut Painter, Camera),
        f: impl FnOnce(&View) -> T,
    ) -> T {
        let mut middle = Painter::new(assets);
        behind(&mut middle);
        self.draw_world(&mut middle);
        let mut front = Painter::new(assets);
        draw_front(&mut front, self.camera);
        if self.mirrored {
            // The whole picture gets mirrored, so mirror this once more.
            let mirror = |s: &mut Sprite| s.mirror_at(self.camera.x);
            front.sprites.iter_mut().for_each(mirror);
        }
        let mut camera = self.camera;
        let shake = if self.game.dead() { 0.0 } else { self.game.env.shake };
        camera.x += (self.clock * 91.0).sin() * shake;
        camera.y += (self.clock * 73.0).cos() * shake;
        let p = &self.game.player;
        f(&View {
            camera,
            env: Some(&self.game.env),
            time: self.clock,
            floor: p.floor,
            ceiling: p.ceiling,
            mirrored: self.mirrored,
            middle: &middle.sprites,
            front: &front.sprites,
        })
    }

    pub fn draw_to(
        &self,
        screen: &Offscreen,
        renderer: &mut Renderer,
        assets: &Assets,
        aspect: f32,
    ) -> Result<(), Error> {
        self.with_view(assets, aspect, |view| screen.draw(renderer, view))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        // A spike in the way, and an end far away.
        Session::new(&Level::parse(";1,8,2,600,3,15;1,1,2,3000,3,900;"), String::new())
    }

    fn run(s: &mut Session, seconds: f32) {
        for _ in 0..(seconds * 60.0) as u32 {
            s.advance(1.0 / 60.0);
        }
    }

    #[test]
    fn restarts_after_a_crash() {
        let mut s = session();
        run(&mut s, 2.0);
        assert!(s.game.dead() && s.attempt == 1);
        run(&mut s, 1.2);
        assert!(!s.game.dead() && s.attempt == 2 && s.game.player.x < 200.0);
    }

    #[test]
    fn practice_goes_on_from_the_last_checkpoint() {
        let mut s = session();
        s.add_checkpoint();
        assert!(s.checkpoints.is_empty(), "only in practice mode");
        s.set_practice(true);
        run(&mut s, 1.0);
        s.add_checkpoint();
        let x = s.game.player.x;
        run(&mut s, 1.0);
        assert!(s.game.dead());
        s.restart();
        assert_eq!(s.game.player.x, x);
        assert!((s.song_position() - 1.0).abs() < 0.02);
        s.remove_checkpoint();
        s.restart();
        assert_eq!(s.game.player.x, 0.0);
    }

    #[test]
    fn pausing_stops_everything() {
        let mut s = session();
        run(&mut s, 0.5);
        let x = s.game.player.x;
        s.paused = true;
        run(&mut s, 0.5);
        assert_eq!(s.game.player.x, x);
    }
}
