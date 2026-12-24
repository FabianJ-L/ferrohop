//! Finds out whether a level can be beaten, to check the game rules.

use std::collections::HashSet;

use ferrohop_level::Level;

use crate::{Env, Event, Game, Player, STEPS};

/// Decides anew this many steps later.
const RHYTHM: u32 = STEPS / 60;

#[derive(Clone)]
struct Try {
    player: Player,
    dual: Option<Player>,
    held: bool,
    /// Number of the state this one came from.
    from: u32,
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
    let game = Game::new(level);
    let mut env: Env = game.env;
    let mut tries = vec![Try { player: game.player, dual: None, held: false, from: 0 }];
    let mut history: Vec<Vec<(u32, bool)>> = Vec::new();
    let mut x = 0.0;
    // Flying past a portal is possible in some places, but never the way on.
    let gates = env.gates();
    let mut gate = 0;
    loop {
        let mut next: Vec<Try> = Vec::new();
        let mut seen = HashSet::new();
        let mut finished = None;
        let mut fired = Vec::new();
        let mut envs = Vec::with_capacity(RHYTHM as usize);
        let lead = &tries[0].player;
        for i in 0..RHYTHM {
            let dx = lead.speed * crate::DT;
            env.step(lead.x + dx * i as f32, dx);
            envs.push(env.clone());
        }
        let mut required = Vec::new();
        while gates.get(gate).is_some_and(|g| g.0 + 45.0 < lead.x) {
            required.push(gates[gate].1);
            gate += 1;
        }
        // Several different portals side by side leave a choice.
        let choice = required.len() > 2;
        for (i, old) in tries.iter().enumerate() {
            for held in [old.held, !old.held] {
                let mut new = Try { held, from: i as u32, ..old.clone() };
                if held && !old.held {
                    new.player.press();
                    if let Some(dual) = &mut new.dual {
                        dual.press();
                    }
                }
                let mut events = Vec::new();
                for env in &envs {
                    crate::step_players(&mut new.player, &mut new.dual, env, held, &mut events);
                    for event in events.drain(..) {
                        if let Event::Touch(trigger) = event {
                            fired.push(trigger);
                        }
                    }
                    if new.player.dead || new.dual.as_ref().is_some_and(|d| d.dead) {
                        break;
                    }
                }
                if new.player.dead || new.dual.as_ref().is_some_and(|d| d.dead) {
                    continue;
                }
                if !choice && !required.iter().all(|&id| new.player.went_through(id)) {
                    continue;
                }
                if new.player.x >= env.end() {
                    finished.get_or_insert(next.len() as u32);
                }
                if seen.insert((new.player.key(), new.dual.as_ref().map(Player::key), held)) {
                    next.push(new);
                }
            }
        }
        for trigger in fired {
            env.fire(trigger as usize);
        }
        if next.len() > width {
            // Keep an even mix of heights, not just the first ones found.
            next.sort_by(|a, b| a.player.y.total_cmp(&b.player.y));
            let all = next.len();
            next = (0..width).map(|i| next[i * all / width].clone()).collect();
        }
        if !next.is_empty() {
            x = next[0].player.x;
            history.push(next.iter().map(|t| (t.from, t.held)).collect());
        }
        if next.is_empty() || finished.is_some() {
            let mut inputs = Vec::with_capacity(history.len());
            let mut i = 0;
            for step in history.iter().rev() {
                let (from, held) = step[i];
                inputs.push(held);
                i = from as usize;
            }
            inputs.reverse();
            let progress = (x / env.end()).min(1.0);
            return Report { progress, x, finished: finished.is_some(), inputs };
        }
        tries = next;
    }
}
