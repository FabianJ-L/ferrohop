//! Lets the bot play level files and prints how far it gets.
//! With `TRACE=1` it also prints the last second of the best try.

use ferrohop_game::{Game, STEPS, bot};

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let trace = std::env::var_os("TRACE").is_some();
    std::thread::scope(|scope| {
        for file in &files {
            scope.spawn(move || {
                let bytes = std::fs::read(file).expect("cannot read the file");
                for entry in ferrohop_level::read_levels(&bytes).expect("not a level file") {
                    let level = entry.parse().expect("broken level");
                    let start = std::time::Instant::now();
                    let r = bot::solve(&level, 400);
                    let name = file.rsplit('/').next().unwrap_or(file);
                    let result = if r.finished { "beaten" } else { "stuck" };
                    let time = start.elapsed().as_secs_f32();
                    let mut out = format!(
                        "{name:9} {result} {:5.1}% x={:.0} {time:.1}s",
                        r.progress * 100.0,
                        r.x
                    );
                    if trace && !r.finished {
                        out += &replay(&level, &r.inputs);
                    }
                    println!("{out}");
                }
            });
        }
    });
}

fn replay(level: &ferrohop_level::Level, inputs: &[bool]) -> String {
    let mut game = Game::new(level);
    let mut last = false;
    let mut out = String::new();
    for (i, &held) in inputs.iter().enumerate() {
        if held && !last {
            game.press();
        }
        last = held;
        for _ in 0..STEPS / 60 {
            game.step(held);
        }
        if i + 60 > inputs.len() && (inputs.len() - i).is_multiple_of(2) {
            let p = &game.player;
            let hold = if held { "#" } else { "" };
            let ground = if p.grounded { "_" } else { "" };
            out += &format!(" {:.0},{:.0}/{:.0}{ground}{hold}", p.x, p.y, p.vy);
        }
    }
    let p = &game.player;
    format!(
        "\n   {:?} g{} mini:{} dual:{} v{}{out}",
        p.mode,
        p.gravity,
        p.mini,
        game.dual.is_some(),
        p.speed
    )
}
