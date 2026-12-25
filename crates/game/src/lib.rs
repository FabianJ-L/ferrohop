//! Game rules: movement, collisions and triggers.
//!
//! The numbers for the movement were found by watching the game and by letting
//! [`bot`] play its levels: a level that can be beaten there must be beatable
//! here. No code of the original game was used.

pub mod bot;
mod env;
mod player;
pub mod vision;

pub use env::{Body, Env, Glow, PLAYER_COLORS, Pose};
pub use player::{Event, Mode, Player};

/// Simulation steps per second. The result does not depend on the frame rate.
pub const STEPS: u32 = 240;
pub const DT: f32 = 1.0 / STEPS as f32;

use ferrohop_level::Level;

/// A running attempt.
#[derive(Clone)]
pub struct Game {
    pub env: Env,
    pub player: Player,
    /// The second player, in dual sections.
    pub dual: Option<Player>,
    pub time: f64,
    pub finished: bool,
    pub events: Vec<Event>,
}

impl Game {
    pub fn new(level: &Level) -> Self {
        let env = Env::new(level);
        let player = Player::new(level);
        Self { env, player, dual: None, time: 0.0, finished: false, events: Vec::new() }
    }

    pub fn dead(&self) -> bool {
        self.player.dead || self.dual.as_ref().is_some_and(|p| p.dead)
    }

    /// Progress through the level from 0 to 1.
    pub fn progress(&self) -> f32 {
        (self.player.x / self.env.end()).clamp(0.0, 1.0)
    }

    pub fn press(&mut self) {
        self.player.press();
        if let Some(dual) = &mut self.dual {
            dual.press();
        }
    }

    /// Advances by [`DT`]. `held` says whether the button is down.
    pub fn step(&mut self, held: bool) {
        if self.dead() || self.finished {
            return;
        }
        self.time += f64::from(DT);
        self.env.step(self.player.x, self.player.speed * DT);
        let first = self.events.len();
        step_players(&mut self.player, &mut self.dual, &self.env, held, &mut self.events);
        for event in &self.events[first..] {
            match event {
                Event::Touch(trigger) => self.env.fire(*trigger as usize),
                Event::Coin(i) | Event::Brick(i) => self.env.hide(*i),
                _ => {}
            }
        }
        self.finished = !self.dead() && self.player.x >= self.env.end();
    }
}

/// Moves one or both players and starts or ends dual mode.
fn step_players(
    player: &mut Player,
    dual: &mut Option<Player>,
    env: &Env,
    held: bool,
    events: &mut Vec<Event>,
) {
    let start = events.len();
    player.step(env, held, events);
    let mut switch = None;
    for event in &events[start..] {
        if let Event::Dual(on) = event {
            switch = Some(*on);
        }
    }
    if switch == Some(false) {
        *dual = None;
    }
    if let Some(other) = dual {
        let start = events.len();
        other.x = player.x - player.speed * DT;
        other.speed = player.speed;
        other.step(env, held, events);
        player.speed = other.speed;
        if events[start..].contains(&Event::Dual(false)) {
            // The one who reaches the portal goes on alone.
            *player = other.clone();
            *dual = None;
        }
    } else if switch == Some(true) {
        let mut other = player.clone();
        other.gravity = -other.gravity;
        other.vy = -other.vy;
        *dual = Some(other);
    }
}
