//! Turns recorded attempts into a video: one alone, or many as ghosts.
//!
//! The file with the attempts is plain text. Lines with `#` set something:
//!
//! ```text
//! #title     Text at the top left
//! #note      Smaller text below, may be repeated
//! #bar       0.42 Text for the training bar at the bottom
//! #song      Path to the music, or `none`
//! #vision    Shows what a learning player sees
//! #from      Seconds to skip at the start
//! #length    Seconds after which the video ends
//! #data      Draws no texts and bars, but writes their values into this file
//! ```
//!
//! Every other line is one attempt: how long the button was up, down, up and so
//! on, in sixtieths of a second. After a tab there may be one digit for every
//! sixtieth that says how much the player wanted to hold the button.
//!
//! The file for `#data` has one record per frame, little endian: progress from
//! 0 to 1 (f32), attempts still alive (u16), button down (u8), how much it
//! wanted to (u8, 255 if unknown), direction of gravity (f32) and, with
//! `#vision`, the picture the player sees with its first row at the head.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use ferrohop_game::bot::{self, Search};
use ferrohop_game::{Game, STEPS, vision};
use ferrohop_render::{Camera, Error, Offscreen, Renderer, Scene, VIEW_HEIGHT};

use crate::draw::{Align, GREY, Painter, WHITE, YELLOW};
use crate::install::Install;
use crate::library;
use crate::session::Session;

const SIZE: (u32, u32) = (1920, 1080);
const FPS: u32 = 60;
const ASPECT: f32 = SIZE.0 as f32 / SIZE.1 as f32;
/// How long the picture stays after the last attempt has ended.
const AFTER: u32 = FPS * 5 / 4;
const GREEN: [f32; 4] = [0.49, 1.0, 0.0, 0.95];
const RED: [f32; 4] = [1.0, 0.3, 0.3, 1.0];

#[derive(Default)]
struct Script {
    title: String,
    notes: Vec<String>,
    bar: Option<(f32, String)>,
    song: Option<PathBuf>,
    vision: bool,
    from: f32,
    length: Option<f32>,
    data: Option<PathBuf>,
    tries: Vec<Recorded>,
}

#[derive(Clone, Default)]
struct Recorded {
    inputs: Vec<bool>,
    sure: Vec<u8>,
}

impl Script {
    fn parse(text: &str) -> Result<Self, Error> {
        let mut new = Self::default();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            if let Some(setting) = line.strip_prefix('#') {
                let (key, value) = setting.split_once(char::is_whitespace).unwrap_or((setting, ""));
                let value = value.trim();
                match key {
                    "title" => new.title = value.into(),
                    "note" => new.notes.push(value.into()),
                    "bar" => {
                        let (part, text) = value.split_once(' ').unwrap_or((value, ""));
                        new.bar = Some((part.parse::<f32>()?.clamp(0.0, 1.0), text.into()));
                    }
                    "song" => new.song = Some(value.into()),
                    "vision" => new.vision = true,
                    "from" => new.from = value.parse()?,
                    "length" => new.length = Some(value.parse()?),
                    "data" => new.data = Some(value.into()),
                    _ => return Err(format!("unknown setting #{key}").into()),
                }
                continue;
            }
            let (runs, sure) = line.split_once('\t').unwrap_or((line, ""));
            let mut one = Recorded::default();
            for (i, run) in runs.split_whitespace().enumerate() {
                let run: usize = run.parse()?;
                if one.inputs.len() + run > 60 * 3600 {
                    return Err("an attempt is longer than an hour".into());
                }
                one.inputs.extend(std::iter::repeat_n(i % 2 == 1, run));
            }
            one.sure = sure.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
            new.tries.push(one);
        }
        if new.tries.is_empty() {
            return Err("there are no attempts in the file".into());
        }
        Ok(new)
    }
}

struct Ghost {
    game: Game,
    recorded: Recorded,
    color: [[f32; 3]; 2],
    held: bool,
}

impl Ghost {
    fn new(level: &Game, recorded: Recorded, number: usize) -> Self {
        // Colours that lie far apart for neighbouring numbers.
        let hue = number as f32 * 0.618;
        let color = |shift: f32| {
            [0.0, 1.0 / 3.0, 2.0 / 3.0]
                .map(|p| ((hue + shift + p) * std::f32::consts::TAU).cos() * 0.45 + 0.55)
        };
        Self { game: level.clone(), recorded, color: [color(0.0), color(0.4)], held: false }
    }

    fn step(&mut self, time: usize) {
        let held = self.recorded.inputs.get(time).copied().unwrap_or(false);
        if held && !self.held {
            self.game.press();
        }
        self.held = held;
        for _ in 0..STEPS / FPS {
            self.game.step(held);
        }
        self.game.events.clear();
    }
}

pub fn tries(file: &str, tries: &str, video: &str) -> Result<(), Error> {
    let text = std::fs::read_to_string(tries).map_err(|e| format!("{tries}: {e}"))?;
    let mut script = Script::parse(&text).map_err(|e| format!("{tries}: {e}"))?;
    let entry = crate::entry(file, "1")?;
    let level = entry.parse()?;
    let install = Install::find();
    let assets = crate::graphics(install.as_ref())?;
    let screen = Offscreen::new(SIZE)?;
    let mut renderer = Renderer::new(&screen.gpu, Offscreen::FORMAT, &assets)?;
    renderer.load(&screen.gpu, &assets, Scene::new(&level, &assets))?;

    // The camera follows the attempt that gets furthest.
    let start = Game::new(&level);
    let recorded = std::mem::take(&mut script.tries);
    let mut ends: Vec<(f32, usize)> = Vec::new();
    for one in &recorded {
        let mut ghost = Ghost::new(&start, one.clone(), 0);
        let mut time = 0;
        while !ghost.game.dead() && !ghost.game.finished && time < one.inputs.len() {
            ghost.step(time);
            time += 1;
        }
        ends.push((ghost.game.player.x, time));
    }
    let first = (0..ends.len()).max_by(|a, b| ends[*a].0.total_cmp(&ends[*b].0)).unwrap_or(0);
    let mut frames = ends[first].1 + AFTER as usize;
    let lead = recorded[first].clone();
    let mut ghosts: Vec<Ghost> = recorded
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i != first)
        .map(|(i, one)| Ghost::new(&start, one, i))
        .collect();

    let mut session = Session::new(&level, String::new());
    session.attempt = 0;
    let skip = (script.from * FPS as f32) as usize;
    if let Some(length) = script.length {
        frames = frames.min(skip + (length * FPS as f32).round() as usize);
    }
    if frames <= skip {
        return Err("#from lies behind the end of the attempts".into());
    }
    let mut data = match &script.data {
        Some(path) => Some(BufWriter::new(
            File::create_new(path).map_err(|e| format!("{}: {e}", path.display()))?,
        )),
        None => None,
    };
    let song = script.song.clone().or_else(|| library::main_song(file, install.as_ref()));
    let song = song.filter(|s| s.is_file());
    let song = song.map(|s| (s, session.song_start + f64::from(script.from)));
    let length = frames.saturating_sub(skip) as f32 / FPS as f32;
    let mut ffmpeg = encoder(video, song, length)?;
    let mut pipe = ffmpeg.stdin.take().ok_or("cannot write to ffmpeg")?;

    for time in 0..frames {
        // Session restarts on its own after a crash, so stop shortly before.
        let over = session.game.dead() || session.game.finished;
        session.hold(!over && lead.inputs.get(time).copied().unwrap_or(false));
        if !over {
            // Exactly four steps, however the numbers are rounded.
            for _ in 0..STEPS / FPS {
                session.tick();
            }
        }
        session.flow(1.0 / FPS as f32);
        for ghost in &mut ghosts {
            let alive = !ghost.game.dead();
            ghost.step(time);
            if alive && ghost.game.dead() {
                session.burst(ghost.game.player.x, ghost.game.player.y, 5);
            }
        }
        if time < skip {
            continue;
        }
        let alive = |g: &Ghost| !g.game.dead();
        let running =
            ghosts.iter().filter(|g| alive(g)).count() + usize::from(!session.game.dead());
        let status = Status {
            script: &script,
            running,
            all: ghosts.len() + 1,
            held: lead.inputs.get(time).copied().unwrap_or(false) && !over,
            sure: lead.sure.get(time).copied(),
        };
        if let Some(data) = &mut data {
            status.write(data, &session)?;
        }
        session.with_extras(
            &assets,
            |out| {
                out.opacity = 0.55;
                for g in ghosts.iter().filter(|g| alive(g)) {
                    out.colors = g.color;
                    let (p, place) = (&g.game.player, (g.game.player.x, g.game.player.y));
                    out.player(p, place, time as f32 / FPS as f32, false);
                }
                (out.colors, out.opacity) = (ferrohop_game::PLAYER_COLORS, 1.0);
            },
            |out, camera| {
                if script.data.is_none() {
                    status.draw(out, camera, &session);
                }
            },
            |view| screen.draw(&mut renderer, view),
        )?;
        pipe.write_all(&screen.pixels()?).map_err(|e| format!("ffmpeg stopped: {e}"))?;
    }
    drop(pipe);
    if let Some(mut data) = data {
        data.flush()?;
    }
    let result = ffmpeg.wait()?;
    let percent = session.percent();
    println!("{video}: {} attempts, best {percent}%, {length:.1} s", ghosts.len() + 1);
    if result.success() { Ok(()) } else { Err("ffmpeg could not make the video".into()) }
}

/// Makes a video of the bot at work: every way it follows, a moment ahead of
/// the player, and in green the one that gets through.
pub fn paths(file: &str, video: &str) -> Result<(), Error> {
    const WIDTH: usize = 400;
    /// How far the search is ahead, and how long its traces stay.
    const AHEAD: usize = 55;
    const BEHIND: usize = 12;

    let level = crate::entry(file, "1")?.parse()?;
    // The demo always shows our own graphics.
    let install = Install::find().filter(|_| file != "demo");
    let assets = crate::graphics(install.as_ref())?;
    let screen = Offscreen::new(SIZE)?;
    let mut renderer = Renderer::new(&screen.gpu, Offscreen::FORMAT, &assets)?;
    renderer.load(&screen.gpu, &assets, Scene::new(&level, &assets))?;

    let inputs = bot::solve(&level, WIDTH).inputs;
    let mut way = Vec::with_capacity(inputs.len());
    let recorded = Recorded { inputs: inputs.clone(), sure: Vec::new() };
    let mut ghost = Ghost::new(&Game::new(&level), recorded, 0);
    for time in 0..inputs.len() {
        ghost.step(time);
        way.push((ghost.game.player.x, ghost.game.player.y));
    }

    let mut search = Search::new(&level, WIDTH);
    let mut trace = Vec::with_capacity(inputs.len());
    while trace.len() < inputs.len() && search.advance(None) {
        trace.push((search.alive().collect::<Vec<_>>(), search.lost().to_vec()));
    }

    let mut session = Session::new(&level, String::new());
    session.attempt = 0;
    let frames = inputs.len() + AFTER as usize;
    let length = frames as f32 / FPS as f32;
    let song = library::main_song(file, install.as_ref()).filter(|s| s.is_file());
    let mut ffmpeg = encoder(video, song.map(|s| (s, session.song_start)), length)?;
    let mut pipe = ffmpeg.stdin.take().ok_or("cannot write to ffmpeg")?;
    for time in 0..frames {
        let over = session.game.dead() || session.game.finished;
        session.hold(!over && inputs.get(time).copied().unwrap_or(false));
        if !over {
            for _ in 0..STEPS / FPS {
                session.tick();
            }
        }
        session.flow(1.0 / FPS as f32);
        let shown = |len: usize| time.saturating_sub(BEHIND).min(len)..(time + AHEAD).min(len);
        let followed = trace[shown(trace.len())].last().map_or(0, |t| t.0.len());
        session.with_extras(
            &assets,
            |out| {
                for (alive, lost) in &trace[shown(trace.len())] {
                    for &place in alive {
                        out.rect(place, (2.0, 2.0), [1.0, 1.0, 1.0, 0.45]);
                    }
                    for &place in lost {
                        out.rect(place, (4.0, 4.0), RED);
                    }
                }
                for &place in &way[shown(way.len())] {
                    out.rect(place, (3.5, 3.5), GREEN);
                }
            },
            |out, camera| {
                let right = camera.x + VIEW_HEIGHT / 2.0 * ASPECT - 8.0;
                let top = camera.y + VIEW_HEIGHT / 2.0;
                if followed > 0 {
                    let text = followed.to_string();
                    out.text(&text, (right, top - 14.0), 18.0, Align::Right, WHITE);
                    out.text("paths", (right, top - 29.0), 9.0, Align::Right, GREY);
                }
            },
            |view| screen.draw(&mut renderer, view),
        )?;
        pipe.write_all(&screen.pixels()?).map_err(|e| format!("ffmpeg stopped: {e}"))?;
    }
    drop(pipe);
    let result = ffmpeg.wait()?;
    println!("{video}: {}%, {length:.1} s", session.percent());
    if result.success() { Ok(()) } else { Err("ffmpeg could not make the video".into()) }
}

fn encoder(
    video: &str,
    song: Option<(PathBuf, f64)>,
    length: f32,
) -> Result<std::process::Child, Error> {
    if Path::new(video).exists() {
        return Err(format!("{video} exists already").into());
    }
    let mut c = Command::new("ffmpeg");
    c.args(["-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba"]);
    c.args(["-s", &format!("{}x{}", SIZE.0, SIZE.1), "-r", &FPS.to_string(), "-i", "-"]);
    if let Some((song, start)) = song {
        c.args(["-ss", &start.to_string(), "-i"]).arg(song);
        let fade = format!("apad,afade=t=out:st={}:d=1", (length - 1.0).max(0.0));
        c.args(["-map", "0:v", "-map", "1:a", "-af", &fade, "-c:a", "aac", "-b:a", "256k"]);
    }
    c.args(["-t", &length.to_string(), "-c:v", "libx264", "-preset", "veryfast", "-crf", "17"]);
    c.args(["-pix_fmt", "yuv420p", "-movflags", "+faststart", video]).stdin(Stdio::piped());
    Ok(c.spawn().map_err(|e| format!("cannot start ffmpeg: {e}"))?)
}

struct Status<'a> {
    script: &'a Script,
    running: usize,
    all: usize,
    held: bool,
    sure: Option<u8>,
}

impl Status<'_> {
    fn write(&self, out: &mut impl Write, session: &Session) -> std::io::Result<()> {
        let player = &session.game.player;
        let done = if session.game.finished { 1.0 } else { session.game.progress() };
        out.write_all(&done.to_le_bytes())?;
        out.write_all(&(self.running as u16).to_le_bytes())?;
        out.write_all(&[u8::from(self.held), self.sure.unwrap_or(255)])?;
        out.write_all(&player.gravity.to_le_bytes())?;
        if self.script.vision {
            let mut picture = vec![0; vision::PICTURE];
            vision::picture(&session.game.env, player, &mut picture);
            out.write_all(&picture)?;
        }
        Ok(())
    }

    fn draw(&self, out: &mut Painter, camera: Camera, session: &Session) {
        let (half_w, half_h) = (VIEW_HEIGHT / 2.0 * ASPECT, VIEW_HEIGHT / 2.0);
        let (left, right) = (camera.x - half_w, camera.x + half_w);
        let (top, bottom) = (camera.y + half_h, camera.y - half_h);

        // Progress in the level, in the middle at the top.
        let done = if session.game.finished { 1.0 } else { session.game.progress() };
        bar(out, (camera.x, top - 9.0), (180.0, 5.0), done, GREEN);
        let place = (camera.x + 96.0, top - 9.0);
        out.text(&format!("{}%", session.percent()), place, 12.0, Align::Left, WHITE);

        out.text(&self.script.title, (left + 8.0, top - 12.0), 14.0, Align::Left, WHITE);
        for (i, note) in self.script.notes.iter().enumerate() {
            let place = (left + 8.0, top - 26.0 - 11.0 * i as f32);
            out.text(note, place, 9.0, Align::Left, YELLOW);
        }
        if self.all > 1 {
            let text = format!("{} / {}", self.running, self.all);
            out.text(&text, (right - 8.0, top - 14.0), 18.0, Align::Right, WHITE);
            out.text("alive", (right - 8.0, top - 29.0), 9.0, Align::Right, GREY);
        }
        if let Some((part, text)) = &self.script.bar {
            let y = bottom + 9.0;
            bar(out, (camera.x, y), (half_w * 2.0 - 20.0, 6.0), *part, YELLOW);
            let text = format!("{text} {:.0}%", part * 100.0);
            out.text(&text, (left + 10.0, y + 11.0), 10.0, Align::Left, WHITE);
        }
        if self.script.vision {
            self.draw_vision(out, (right - 8.0, top - 40.0), session);
        }
    }

    /// The picture the network gets, cell by cell, and what it does with it.
    fn draw_vision(&self, out: &mut Painter, (right, top): (f32, f32), session: &Session) {
        const CELL: f32 = 3.8;
        let (width, height) = (vision::COLUMNS as f32 * CELL, vision::ROWS as f32 * CELL);
        let left = right - width;
        let middle = (left + width / 2.0, top - height / 2.0);
        out.rect(middle, (width + 3.0, height + 3.0), [0.0, 0.0, 0.0, 0.75]);
        let mut picture = vec![0; vision::PICTURE];
        vision::picture(&session.game.env, &session.game.player, &mut picture);
        const COLORS: [[f32; 3]; vision::CHANNELS] = [
            [0.55, 0.65, 0.85],
            [1.0, 0.25, 0.25],
            [1.0, 0.5, 0.9],
            [1.0, 0.9, 0.2],
            [1.0, 0.4, 0.2],
            [1.0, 0.5, 0.9],
            [1.0, 0.9, 0.2],
            [1.0, 0.4, 0.2],
            [0.2, 0.9, 1.0],
            [0.8, 0.4, 1.0],
        ];
        let up = session.game.player.gravity;
        for (i, &value) in picture.iter().enumerate().filter(|(_, v)| **v > 0) {
            let (channel, cell) =
                (i / vision::ROWS / vision::COLUMNS, i % (vision::ROWS * vision::COLUMNS));
            let (row, column) = (cell / vision::COLUMNS, cell % vision::COLUMNS);
            // Row 0 is at the head of the player, so turn it back for people.
            let y = middle.1 + up * (vision::ROWS as f32 / 2.0 - row as f32 - 0.5) * CELL;
            let place = (left + (column as f32 + 0.5) * CELL, y);
            let [r, g, b] = COLORS[channel];
            let opacity = 0.2 + 0.8 * f32::from(value) / 255.0;
            out.rect(place, (CELL - 0.5, CELL - 0.5), [r, g, b, opacity]);
        }
        let player = (left + vision::BEHIND as f32 * CELL, middle.1);
        out.rect(player, (CELL * 1.6, CELL * 1.6), GREEN);

        let y = top - height - 12.0;
        let color = if self.held { GREEN } else { GREY };
        out.text(if self.held { "HOLD" } else { "-" }, (left, y), 12.0, Align::Left, color);
        if let Some(sure) = self.sure {
            let wide = width - 50.0;
            let tone = if self.held { GREEN } else { RED };
            bar(out, (right - wide / 2.0, y), (wide, 5.0), f32::from(sure) / 9.0, tone);
        }
    }
}

fn bar(out: &mut Painter, (x, y): (f32, f32), (w, h): (f32, f32), part: f32, color: [f32; 4]) {
    out.rect((x, y), (w + 3.0, h + 3.0), [0.0, 0.0, 0.0, 0.5]);
    out.rect((x - w / 2.0 * (1.0 - part), y), (w * part, h), color);
}

/// How far an attempt gets.
#[cfg(test)]
fn finish(level: &ferrohop_level::Level, recorded: Recorded) -> f32 {
    let mut ghost = Ghost::new(&Game::new(level), recorded, 0);
    for time in 0..ghost.recorded.inputs.len() {
        ghost.step(time);
    }
    ghost.game.progress()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_attempts_and_settings() {
        let text = "#title Hello there\n#bar 0.5 Training\n#vision\n2 3 1\t012345\n0 4\n";
        let script = Script::parse(text).unwrap();
        assert_eq!(script.title, "Hello there");
        assert_eq!(script.bar, Some((0.5, "Training".into())));
        assert!(script.vision);
        assert_eq!(script.tries[0].inputs, [false, false, true, true, true, false]);
        assert_eq!(script.tries[0].sure, [0, 1, 2, 3, 4, 5]);
        assert_eq!(script.tries[1].inputs, [true; 4]);
        assert!(Script::parse("#title nothing else").is_err());
    }

    #[test]
    fn ghosts_play_like_the_bot() {
        let level = crate::demo::entry().parse().unwrap();
        let inputs = ferrohop_game::bot::solve(&level, 400).inputs;
        assert_eq!(finish(&level, Recorded { inputs, sure: Vec::new() }), 1.0);
    }
}
