//! Finds out whether a level can be beaten, to check the game rules, and how
//! exactly the button has to be pressed for that.

use std::collections::VecDeque;
use std::collections::hash_map::{Entry, HashMap};

use ferrohop_level::Level;

use crate::{DT, Env, Event, Game, Player, STEPS};

/// Decides anew this many steps later.
const RHYTHM: u32 = STEPS / 60;
/// Presses are moved by up to this many sixtieths of a second.
pub const MOST: u32 = 12;
/// A moved press is fine if the bot survives this many sixtieths afterwards.
const AFTER: usize = 60;
/// Ways to play that are followed after a moved press.
const WIDTH_AFTER: usize = 60;

#[derive(Clone)]
struct Try {
    player: Player,
    dual: Option<Player>,
    held: bool,
    /// Number of the state this one came from.
    from: u32,
    /// How often the button went up or down so far.
    changes: u32,
}

impl Try {
    fn dead(&self) -> bool {
        self.player.dead || self.dual.as_ref().is_some_and(|d| d.dead)
    }

    /// The same way to play, with the button up or down from now on.
    fn turn(&self, from: usize, held: bool) -> Self {
        let mut new = Self { held, from: from as u32, ..self.clone() };
        new.changes += u32::from(held != self.held);
        if held && !self.held {
            new.player.press();
            if let Some(dual) = &mut new.dual {
                dual.press();
            }
        }
        new
    }
}

/// Many ways to play a level, followed at the same time.
#[derive(Clone)]
pub struct Search {
    env: Env,
    width: usize,
    tries: Vec<Try>,
    /// Flying past a portal is possible in some places, but never the way on.
    gates: Vec<(f32, u32)>,
    gate: usize,
    lost: Vec<(f32, f32)>,
}

impl Search {
    pub fn new(level: &Level, width: usize) -> Self {
        let Game { env, player, .. } = Game::new(level);
        let gates = env.gates();
        let tries = vec![Try { player, dual: None, held: false, from: 0, changes: 0 }];
        Self { env, width, tries, gates, gate: 0, lost: Vec::new() }
    }

    /// Where the players are that are still alive.
    pub fn alive(&self) -> impl Iterator<Item = (f32, f32)> {
        self.tries.iter().map(|t| (t.player.x, t.player.y))
    }

    /// Where players crashed during the last sixtieth of a second.
    pub fn lost(&self) -> &[(f32, f32)] {
        &self.lost
    }

    pub fn finished(&self) -> bool {
        self.tries.iter().any(|t| t.player.x >= self.env.end())
    }

    /// Plays a sixtieth of a second, with the button up and down or only as
    /// told. Returns false if nobody survives.
    pub fn advance(&mut self, only: Option<bool>) -> bool {
        self.lost.clear();
        let Some(lead) = self.tries.first() else { return false };
        let (x, dx) = (lead.player.x, lead.player.speed * DT);
        let mut required = Vec::new();
        while self.gates.get(self.gate).is_some_and(|g| g.0 + 45.0 < x) {
            required.push(self.gates[self.gate].1);
            self.gate += 1;
        }
        // Several different portals side by side leave a choice.
        let choice = required.len() > 2;

        let mut all = Vec::with_capacity(self.tries.len() * 2);
        for (i, old) in self.tries.iter().enumerate() {
            match only {
                Some(held) => all.push(old.turn(i, held)),
                None => all.extend([old.held, !old.held].map(|held| old.turn(i, held))),
            }
        }
        let (mut events, mut fired) = (Vec::new(), Vec::new());
        for i in 0..RHYTHM {
            self.env.step(x + dx * i as f32, dx);
            for one in all.iter_mut().filter(|t| !t.dead()) {
                crate::step_players(
                    &mut one.player,
                    &mut one.dual,
                    &self.env,
                    one.held,
                    &mut events,
                );
                for event in events.drain(..) {
                    if let Event::Touch(trigger) = event {
                        fired.push(trigger);
                    }
                }
            }
        }
        for trigger in fired {
            self.env.fire(trigger as usize);
        }

        let mut next: Vec<Try> = Vec::new();
        let mut seen = HashMap::new();
        for new in all {
            if new.dead() {
                self.lost.push((new.player.x, new.player.y));
                continue;
            }
            if !choice && !required.iter().all(|&id| new.player.went_through(id)) {
                continue;
            }
            // Of ways that lead to the same place, keep the calmest.
            match seen.entry((new.player.key(), new.dual.as_ref().map(Player::key), new.held)) {
                Entry::Vacant(place) => {
                    place.insert(next.len());
                    next.push(new);
                }
                Entry::Occupied(place) => {
                    let old = &mut next[*place.get()];
                    if new.changes < old.changes {
                        *old = new;
                    }
                }
            }
        }
        if next.len() > self.width {
            // Keep an even mix of heights, not just the first ones found.
            next.sort_by(|a, b| a.player.y.total_cmp(&b.player.y));
            let all = next.len();
            next = (0..self.width).map(|i| next[i * all / self.width].clone()).collect();
        }
        self.tries = next;
        !self.tries.is_empty()
    }

    /// Whether some way to play goes on for a while.
    fn survives(mut self) -> bool {
        self.width = WIDTH_AFTER;
        (0..AFTER).all(|_| self.finished() || self.advance(None))
    }
}

pub struct Report {
    pub progress: f32,
    pub x: f32,
    pub finished: bool,
    /// Whether to hold the button, for each sixtieth of a second.
    pub inputs: Vec<bool>,
}

/// Follows up to `width` different ways to play at the same time.
pub fn solve(level: &Level, width: usize) -> Report {
    let mut search = Search::new(level, width);
    let mut history: Vec<Vec<(u32, bool)>> = Vec::new();
    let (mut x, mut last) = (0.0, 0);
    while !search.finished() && search.advance(None) {
        x = search.tries[0].player.x;
        history.push(search.tries.iter().map(|t| (t.from, t.held)).collect());
        let calmest = search.tries.iter().enumerate().min_by_key(|(_, t)| t.changes);
        last = calmest.map_or(0, |(i, _)| i);
    }
    let mut inputs = Vec::with_capacity(history.len());
    for step in history.iter().rev() {
        let (from, held) = step[last];
        inputs.push(held);
        last = from as usize;
    }
    inputs.reverse();
    let progress = (x / search.env.end()).min(1.0);
    Report { progress, x, finished: search.finished(), inputs }
}

/// One press of the button and how far it can be moved, in sixtieths of a
/// second, if everything after it is played well. [`MOST`] means that or more.
#[derive(Debug, Clone, PartialEq)]
pub struct Press {
    pub progress: f32,
    pub early: u32,
    pub late: u32,
}

impl Press {
    /// Length of the time in which the press works, in milliseconds.
    pub fn window(&self) -> f32 {
        (self.early + self.late + 1) as f32 * 1000.0 / 60.0
    }

    /// Whether the press works however far it was moved.
    pub fn free(&self) -> bool {
        self.early == MOST && self.late == MOST
    }
}

/// Measures how exact every press of a recorded attempt has to be. Says
/// nothing about when to let go. Stops where the attempt crashes.
pub fn presses(level: &Level, inputs: &[bool]) -> Vec<Press> {
    let mut now = Search::new(level, 1);
    let end = now.env.end();
    // The states before the last few sixtieths, the newest at the back.
    let mut past: VecDeque<Search> = VecDeque::new();
    let mut found = Vec::new();
    for &held in inputs {
        if held && !now.tries[0].held {
            let progress = (now.tries[0].player.x / end).clamp(0.0, 1.0);
            found.push(Press { progress, early: early(&past), late: late(&now) });
        }
        if past.len() == MOST as usize {
            past.pop_front();
        }
        past.push_back(now.clone());
        if now.finished() || !now.advance(Some(held)) {
            break;
        }
    }
    found
}

fn early(past: &VecDeque<Search>) -> u32 {
    for (moved, state) in past.iter().rev().enumerate() {
        // Earlier than this the button was still down from the press before.
        if state.tries[0].held {
            return MOST;
        }
        let mut state = state.clone();
        if !(state.advance(Some(true)) && state.survives()) {
            return moved as u32;
        }
    }
    MOST
}

fn late(now: &Search) -> u32 {
    let mut waiting = now.clone();
    for moved in 0..MOST {
        if !waiting.advance(Some(false)) {
            return moved;
        }
        let mut state = waiting.clone();
        if !state.finished() && !(state.advance(Some(true)) && state.survives()) {
            return moved;
        }
    }
    MOST
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of spikes on the ground, each a third of a second or more apart.
    fn level(spikes: &[u32]) -> Level {
        let mut text = String::from("kS38,,kA2,0,kA4,0;");
        for x in spikes {
            text += &format!("1,8,2,{x},3,15;");
        }
        text += "1,1,2,2000,3,615;";
        ferrohop_level::LevelEntry { data: text, ..Default::default() }.parse().unwrap()
    }

    fn tightest(level: &Level) -> f32 {
        let report = solve(level, 100);
        assert!(report.finished);
        let presses = presses(level, &report.inputs);
        presses.iter().map(Press::window).fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn wider_spikes_leave_less_time() {
        let one = tightest(&level(&[900]));
        let two = tightest(&level(&[900, 930]));
        let three = tightest(&level(&[900, 930, 960]));
        assert!(one > two && two > three, "{one} {two} {three}");
        assert!(three < 100.0, "{three}");
    }

    #[test]
    fn presses_without_danger_are_free() {
        let level = level(&[]);
        let mut inputs = vec![false; 60];
        inputs.extend([true; 5]);
        inputs.extend([false; 60]);
        let presses = presses(&level, &inputs);
        assert_eq!(presses.len(), 1);
        assert!(presses[0].free(), "{presses:?}");
    }

    #[test]
    fn solves_what_it_reports() {
        let level = level(&[600, 900, 930, 1400]);
        let mut game = Game::new(&level);
        let mut last = false;
        for held in solve(&level, 100).inputs {
            if held && !last {
                game.press();
            }
            last = held;
            for _ in 0..RHYTHM {
                game.step(held);
            }
        }
        assert!(game.finished);
    }
}
