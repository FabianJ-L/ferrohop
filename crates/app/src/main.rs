mod audio;
mod demo;
mod draw;
mod film;
mod install;
mod library;
mod menu;
mod session;
mod window;

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use ferrohop_game::{Env, bot};
use ferrohop_level::{LevelEntry, encode_level_string, read_levels};
use ferrohop_render::{Assets, Camera, Error, Offscreen, Renderer, Scene, View};

use install::Install;
use library::Item;
use session::Session;

/// Normal scroll speed in level units per second.
const SPEED: f32 = 311.58;
/// Camera height that leaves some ground visible.
const CAMERA_Y: f32 = 110.0;
const SCREEN: (u32, u32) = (1920, 1080);
const FILM: (u32, u32) = (960, 540);

const USAGE: &str = "Usage:
  ferrohop                           open the menu
  ferrohop demo                      play the demo level
  ferrohop play <file> [level]       play a level from a file
  ferrohop info <file>               list the levels in a .dat, .gmd or level string file
  ferrohop film <file> <folder>      save pictures of the bot playing a level
  ferrohop film-tries <file> <tries> <video>
                                     make a video of recorded attempts, needs ffmpeg
  ferrohop film-paths <file> <video> make a video of all the ways the bot tries, needs ffmpeg
  ferrohop fairness <file> [level]   measure how exactly the button has to be pressed
  ferrohop export-demo <file>        save the demo level as a file
  ferrohop bench <file> [level]      measure the drawing speed at the fullest spot
  ferrohop bench-run <width> <height> <file>...
                                     let the bot play levels and time every frame
  ferrohop shot <file> <x> <png>     let the bot play up to position x and save a picture
  ferrohop shot menu <png>           save a picture of the menu
  ferrohop gen <file> <objects> [blocks]
                                     write an artificial level of the given length

[level] is the number from the list, 1 by default.
Playing: Space, Up, W or mouse button to jump, Esc pauses, R restarts,
P switches practice mode, Z and X set and remove checkpoints,
+ and - change the volume, V toggles vsync, F11 toggles full screen.

Graphics, songs and levels come from an installed copy of Geometry Dash, found
through Steam. FERROHOP_RESOURCES and FERROHOP_SAVES name other folders.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        [] => menu(),
        ["play", file] => play(file, "1"),
        ["play", file, number] => play(file, number),
        ["info", file] => info(file),
        ["demo"] => play("demo", "1"),
        ["film", file, folder] => film(file, folder),
        ["film-tries", file, tries, video] => film::tries(file, tries, video),
        ["film-paths", file, video] => film::paths(file, video),
        ["fairness", file] => fairness(file, "1"),
        ["fairness", file, number] => fairness(file, number),
        ["export-demo", file] => export_demo(file),
        ["bench", file] => bench(file, "1"),
        ["bench-run", width, height, ref files @ ..] => bench_run(width, height, files),
        ["bench", file, number] => bench(file, number),
        ["shot", file, x, png] => shot(file, x, png),
        ["shot", "menu", png] => shot_menu(png),
        ["gen", file, count] => generate(file, count, None),
        ["gen", file, count, blocks] => generate(file, count, Some(blocks)),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn menu() -> Result<(), Error> {
    let Some(install) = Install::find() else {
        println!(
            "No installed copy of Geometry Dash found, so there is only the demo level.\n\
             If there is one, set FERROHOP_RESOURCES to its Resources folder."
        );
        let items = vec![Item::from_entry(demo::entry(), None)];
        return window::run(None, Assets::builtin(), items, false);
    };
    // Both take a moment, so do them at the same time.
    let (assets, levels) = std::thread::scope(|scope| {
        let levels = scope.spawn(|| library::levels(&install));
        (Assets::load(&install.resources), levels.join())
    });
    let levels = levels.map_err(|_| "cannot read the levels")?;
    window::run(Some(&install), assets?, levels, false)
}

/// Graphics of the installed game, or our own simple shapes.
fn graphics(install: Option<&Install>) -> Result<Assets, Error> {
    install.map_or_else(|| Ok(Assets::builtin()), |i| Assets::load(&i.resources))
}

fn entry(file: &str, number: &str) -> Result<LevelEntry, Error> {
    if file == "demo" {
        return Ok(demo::entry());
    }
    let mut levels = read(file)?;
    let index = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    match index {
        Some(i) if i < levels.len() => Ok(levels.swap_remove(i)),
        _ => Err(format!("{file}: no level {number}, it has {}", levels.len()).into()),
    }
}

fn play(file: &str, number: &str) -> Result<(), Error> {
    // The demo always shows our own graphics.
    let install = Install::find().filter(|_| file != "demo");
    let mut entry = entry(file, number)?;
    if entry.name.is_empty() {
        let name = Path::new(file).file_stem().unwrap_or_default();
        entry.name = name.to_string_lossy().into_owned();
    }
    let item = Item::from_entry(entry, install.as_ref());
    window::run(install.as_ref(), graphics(install.as_ref())?, vec![item], true)
}

fn read(file: &str) -> Result<Vec<LevelEntry>, Error> {
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    Ok(read_levels(&bytes).map_err(|e| format!("{file}: {e}"))?)
}

fn info(file: &str) -> Result<(), Error> {
    let levels = read(file)?;
    println!("{} level(s)", levels.len());

    let mut failed = 0;
    for (i, entry) in levels.iter().enumerate() {
        let number = i + 1;
        let name = if entry.name.is_empty() { "(unnamed)" } else { &entry.name };
        let start = Instant::now();
        let level = match entry.parse() {
            Ok(level) => level,
            Err(e) => {
                println!("\n{number}. {name}: ERROR: {e}");
                failed += 1;
                continue;
            }
        };
        let time = start.elapsed();

        let mut ids = BTreeMap::<u32, usize>::new();
        for o in &level.objects {
            *ids.entry(o.id).or_default() += 1;
        }
        let mut ids: Vec<_> = ids.into_iter().collect();
        ids.sort_by_key(|&(id, n)| (std::cmp::Reverse(n), id));
        let top: Vec<_> = ids.iter().take(5).map(|(id, n)| format!("{id} ({n}x)")).collect();

        println!("\n{number}. {name}");
        println!("  objects   {} ({} unreadable entries)", level.objects.len(), level.skipped);
        println!("  length    {:.0} blocks", level.length() / 30.0);
        println!("  colors    {}", level.colors.len());
        println!("  top IDs   {}", top.join(", "));
        println!("  loaded in {:.1} ms", time.as_secs_f64() * 1000.0);
    }
    if failed > 0 {
        return Err(format!("{failed} level(s) could not be read").into());
    }
    Ok(())
}

fn shot(file: &str, x: &str, png: &str) -> Result<(), Error> {
    let x: f32 = x.parse().map_err(|_| "<x> must be a number")?;
    let level = entry(file, "1")?.parse()?;
    let assets = graphics(Install::find().filter(|_| file != "demo").as_ref())?;
    let screen = Offscreen::new(SCREEN)?;
    let mut renderer = Renderer::new(&screen.gpu, Offscreen::FORMAT, &assets)?;
    renderer.load(&screen.gpu, &assets, Scene::new(&level, &assets))?;

    let mut session = Session::new(&level, String::new());
    for held in bot::solve(&level, 400).inputs {
        if session.game.player.x >= x {
            break;
        }
        session.hold(held);
        session.advance(1.0 / 60.0);
    }
    let reached = session.game.player.x;
    if reached < x {
        println!("the bot only reached {reached:.0}");
    }
    session.draw_to(&screen, &mut renderer, &assets, SCREEN.0 as f32 / SCREEN.1 as f32)?;

    save_picture(&screen, png, SCREEN)
}

/// Saves pictures of the bot playing, 30 per second, to make videos from.
fn film(file: &str, folder: &str) -> Result<(), Error> {
    let level = entry(file, "1")?.parse()?;
    let assets = graphics(Install::find().filter(|_| file != "demo").as_ref())?;
    let screen = Offscreen::new(FILM)?;
    let mut renderer = Renderer::new(&screen.gpu, Offscreen::FORMAT, &assets)?;
    renderer.load(&screen.gpu, &assets, Scene::new(&level, &assets))?;
    let mut session = Session::new(&level, String::new());
    for (i, held) in bot::solve(&level, 400).inputs.into_iter().enumerate() {
        session.hold(held);
        session.advance(1.0 / 60.0);
        if i % 2 == 0 {
            session.draw_to(&screen, &mut renderer, &assets, FILM.0 as f32 / FILM.1 as f32)?;
            let png = Path::new(folder).join(format!("{:05}.png", i / 2));
            save_picture(&screen, &png.to_string_lossy(), FILM)?;
        }
    }
    Ok(())
}

/// Prints how far presses can be off, for the way the bot found.
fn fairness(file: &str, number: &str) -> Result<(), Error> {
    const SHOWN: usize = 5;
    let level = entry(file, number)?.parse()?;
    let report = bot::solve(&level, 400);
    if !report.finished {
        println!(
            "the bot only gets to {:.1}%, so this is about that part",
            report.progress * 100.0
        );
    }
    let mut presses = bot::presses(&level, &report.inputs);
    let all = presses.len();
    presses.retain(|p| !p.free());
    println!("presses    {all}, {} of them need timing", presses.len());
    if presses.is_empty() {
        return Ok(());
    }
    presses.sort_by(|a, b| a.window().total_cmp(&b.window()));
    let below = |limit: f32| presses.iter().filter(|p| p.window() < limit).count();
    println!("typical    {:.0} ms to press", presses[presses.len() / 2].window());
    println!("very tight {} below 40 ms, {} below 80 ms", below(40.0), below(80.0));
    println!("tightest");
    for p in presses.iter().take(SHOWN) {
        println!("  at {:4.1}%  {:3.0} ms", p.progress * 100.0, p.window());
    }
    println!("Steps of 17 ms. Another way through the level may be easier.");
    Ok(())
}

fn export_demo(file: &str) -> Result<(), Error> {
    let mut out = std::fs::File::create_new(file).map_err(|e| format!("{file}: {e}"))?;
    std::io::Write::write_all(&mut out, demo::entry().data.as_bytes())?;
    Ok(())
}

fn shot_menu(png: &str) -> Result<(), Error> {
    let install = Install::find();
    let assets = graphics(install.as_ref())?;
    let screen = Offscreen::new(SCREEN)?;
    let mut renderer = Renderer::new(&screen.gpu, Offscreen::FORMAT, &assets)?;
    // Only the levels of the game itself: pictures should not show anyone's saves.
    let items = match install {
        Some(install) => library::levels(&Install { saves: None, ..install }),
        None => vec![Item::from_entry(demo::entry(), None)],
    };
    let check = |i: &Item| i.load().ok().map(|level| library::Support::of(&level));
    let support: Vec<_> = items.iter().map(check).collect();
    let progress = library::Progress::default();
    menu::Menu::default()
        .with_view(&assets, &items, &support, &progress, 0.0, |v| screen.draw(&mut renderer, v))?;
    save_picture(&screen, png, SCREEN)
}

fn save_picture(screen: &Offscreen, png: &str, size: (u32, u32)) -> Result<(), Error> {
    let out = std::fs::File::create_new(png).map_err(|e| format!("{png}: {e}"))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(out), size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&screen.pixels()?)?;
    Ok(())
}

/// Scrolls through the fullest spot at normal speed, one frame at a time.
///
/// Every frame is finished before the next one starts, so the times include
/// all CPU and GPU work but nothing a window or vsync would add.
fn bench(file: &str, number: &str) -> Result<(), Error> {
    const WARMUP: usize = 200;
    const FRAMES: usize = 5000;
    const LIMIT: Duration = Duration::from_secs(15);

    let level = entry(file, number)?.parse()?;
    let assets = graphics(Install::find().as_ref())?;
    let scene = Scene::new(&level, &assets);
    let (total, start_x) = (scene.sprite_count(), scene.densest_x());
    let screen = Offscreen::new(SCREEN)?;
    let mut renderer = Renderer::new(&screen.gpu, Offscreen::FORMAT, &assets)?;
    renderer.load(&screen.gpu, &assets, scene)?;
    // Triggers run too, as they do while playing.
    let mut env = Env::new(&level);
    env.step(start_x, 0.0);

    let mut times = Vec::with_capacity(FRAMES);
    let mut most_visible = 0;
    let begin = Instant::now();
    for i in 0..WARMUP + FRAMES {
        let x = start_x + i.saturating_sub(WARMUP) as f32 * SPEED / 240.0;
        let start = Instant::now();
        env.step(x, SPEED / 240.0);
        let camera = Camera { x, y: CAMERA_Y };
        screen.draw(&mut renderer, &View { env: Some(&env), ..View::new(camera) })?;
        if i >= WARMUP {
            times.push(start.elapsed().as_secs_f64());
            most_visible = most_visible.max(renderer.visible_count());
        }
        if begin.elapsed() > LIMIT && times.len() >= 100 {
            break;
        }
    }

    let average = times.iter().sum::<f64>() / times.len() as f64;
    times.sort_by(|a, b| b.total_cmp(a));
    let slowest = &times[..times.len().div_ceil(100)];
    let low = slowest.iter().sum::<f64>() / slowest.len() as f64;
    println!("GPU        {}", screen.gpu.name());
    println!("picture    {}x{}, {} frames", SCREEN.0, SCREEN.1, times.len());
    println!("sprites    {total}, up to {most_visible} drawn per frame");
    println!("average    {:.0} FPS ({:.2} ms)", 1.0 / average, average * 1000.0);
    println!("1% low     {:.0} FPS ({:.2} ms)", 1.0 / low, low * 1000.0);
    Ok(())
}

/// Plays whole levels at 120 frames per second of game time, without waiting
/// between the frames, and prints how long they took.
fn bench_run(width: &str, height: &str, files: &[&str]) -> Result<(), Error> {
    let side = |text: &str| match text.parse::<u32>() {
        Ok(n) if (1..=8192).contains(&n) => Ok(n),
        _ => Err("<width> and <height> must be numbers from 1 to 8192"),
    };
    let size = (side(width)?, side(height)?);
    let start = Instant::now();
    let assets = graphics(Install::find().as_ref())?;
    let graphics_time = start.elapsed();
    let start = Instant::now();
    let screen = Offscreen::new(size)?;
    let mut renderer = Renderer::new(&screen.gpu, Offscreen::FORMAT, &assets)?;
    println!("GPU {}, picture {}x{}", screen.gpu.name(), size.0, size.1);
    println!("graphics {:.0} ms, renderer {:.0} ms", ms(graphics_time), ms(start.elapsed()));
    println!("file        load   frames  average      99%    99.9%    worst    logic  over 8.3 ms");

    for file in files {
        let entry = entry(file, "1")?;
        let inputs = bot::solve(&entry.parse()?, 400).inputs;
        let start = Instant::now();
        let level = entry.parse()?;
        renderer.load(&screen.gpu, &assets, Scene::new(&level, &assets))?;
        let mut session = Session::new(&level, String::new());
        let load = start.elapsed();

        let mut times = Vec::with_capacity(inputs.len() * 2);
        let mut logic = Duration::ZERO;
        let aspect = size.0 as f32 / size.1 as f32;
        for held in inputs {
            session.hold(held);
            for _ in 0..2 {
                let start = Instant::now();
                session.advance(1.0 / 120.0);
                logic += start.elapsed();
                session.draw_to(&screen, &mut renderer, &assets, aspect)?;
                times.push(start.elapsed());
            }
        }
        let count = times.len();
        if count == 0 {
            return Err(format!("{file}: nothing to play").into());
        }
        let average = ms(times.iter().sum()) / count as f64;
        let late = times.iter().filter(|t| ms(**t) > 1000.0 / 120.0).count();
        times.sort();
        let at = |part: f64| ms(times[((count - 1) as f64 * part) as usize]);
        println!(
            "{:<8} {:>5.0} ms {count:>7} {average:>5.2} ms {:>5.2} ms {:>5.2} ms {:>5.2} ms {:>5.3} ms {late:>8}",
            Path::new(file).file_stem().unwrap_or_default().to_string_lossy(),
            ms(load),
            at(0.99),
            at(0.999),
            at(1.0),
            ms(logic) / count as f64,
        );
    }
    Ok(())
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// Original content, so benchmarks can be shared without anyone's levels.
fn generate(file: &str, count: &str, blocks: Option<&str>) -> Result<(), Error> {
    let count: u32 = count.parse().map_err(|_| "<objects> must be a number")?;
    let columns = count.div_ceil(20).max(1);
    let spacing = match blocks {
        Some(blocks) => {
            let blocks: u32 = blocks.parse().map_err(|_| "[blocks] must be a whole number")?;
            blocks as f32 * 30.0 / columns as f32
        }
        None => 10.0,
    };
    let mut text = String::from("kS38,1_30_2_40_3_90_6_1000_7_1|1_20_2_25_3_60_6_1001_7_1");
    let palette = [[60, 200, 255], [255, 90, 160], [255, 200, 60], [120, 255, 140]];
    for (i, [r, g, b]) in palette.iter().enumerate() {
        write!(text, "|1_{r}_2_{g}_3_{b}_6_{}_7_1", i + 1)?;
    }
    write!(text, "|1_90_2_60_3_255_5_1_6_5_7_0.4,kA2,0,kA4,0;")?;
    for i in 0..count {
        // 20 objects per column, with varying type, rotation and scale.
        let (column, row) = (i / 20, i % 20);
        let id = [1, 1, 8, 1, 36, 1, 8, 1, 12, 1, 1][(i % 11) as usize];
        write!(
            text,
            "1,{id},2,{},3,{},6,{},21,{},24,{},32,{},57,{};",
            column as f32 * spacing + 15.0,
            row * 30 + 15,
            (i % 7) * 15,
            1 + i % 5,
            i % 3 * 2 + 1,
            0.3 + (i % 6) as f32 * 0.15,
            1 + i % 50,
        )?;
    }
    // create_new: never overwrite an existing file, it could be a save file.
    let mut out = std::fs::File::create_new(file).map_err(|e| format!("{file}: {e}"))?;
    std::io::Write::write_all(&mut out, encode_level_string(&text).as_bytes())?;
    println!("wrote {count} objects to {file}");
    Ok(())
}
