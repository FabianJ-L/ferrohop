# ferrohop

**A fast, open source rhythm platformer engine in Rust that plays Geometry Dash
levels**, using the graphics, songs and levels of your own installed copy. It
also runs without the game, with its own demo level and graphics.

[![CI](https://github.com/FabianJ-L/ferrohop/actions/workflows/ci.yml/badge.svg)](https://github.com/FabianJ-L/ferrohop/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/FabianJ-L/ferrohop)](https://github.com/FabianJ-L/ferrohop/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[![Watch the ferrohop trailer on YouTube](https://i.ytimg.com/vi/1VJNh6ef6G8/maxresdefault.jpg)](https://youtu.be/1VJNh6ef6G8)

**[▶ Watch the trailer](https://youtu.be/1VJNh6ef6G8)** (50 seconds) to see it with the
graphics and levels of an installed copy. Without the game you get the built-in
demo level, here played by the bot:

![The built-in demo level, played by the bot](docs/demo.gif)

> Unofficial fan project. Not affiliated with, endorsed or sponsored by RobTop
> Games. "Geometry Dash" is a trademark of its owner and is only used to
> describe compatibility. **No game files are included**, see [LEGAL.md](LEGAL.md).
> If you like the game, [buy it](https://store.steampowered.com/app/322170/Geometry_Dash/).

## Features

- All eight modes: cube, ship, ball, UFO, wave, robot, spider, swing
- Orbs, pads, portals, slopes, dual, mirror and mini
- Move, rotate, follow, alpha, toggle, spawn, stop, pulse, shake and color triggers
- Music, practice mode with checkpoints, saved progress
- Opens main levels, levels saved in the game, and `.gmd` files
- Native on Linux, no Proton needed. The Windows build is new: it passes the
  automatic tests, but has hardly been played. macOS is untested and has no
  download yet, building it yourself may work
- A bot that beats main levels 1 to 18, used to check the game rules. It also
  measures how many milliseconds each press leaves a player

## Try it

Download it from the [releases page](https://github.com/FabianJ-L/ferrohop/releases/latest),
unpack it and start `ferrohop`. If Geometry Dash is installed through Steam, its
levels show up in the menu. If not, there is the demo level.

Or build it yourself with [Rust](https://rustup.rs). On Linux, sound needs the
ALSA development files (`alsa-lib` on Arch, `libasound2-dev` on Debian and Ubuntu).

```sh
git clone https://github.com/FabianJ-L/ferrohop
cd ferrohop
cargo run --release            # menu
cargo run --release -- demo    # only the demo level
```

You need a GPU with Vulkan, Direct3D 12 or Metal.

| Key | |
|---|---|
| Space, Up, W, mouse button | jump |
| Esc | pause |
| R / P | restart / practice mode |
| Z / X | set / remove a checkpoint |
| + / - | volume |
| V / F11 | vsync / full screen |

If the game is not found, set `FERROHOP_RESOURCES` to its `Resources` folder.
Files of the original game are only read, never changed. Progress is kept in
`~/.local/share/ferrohop/progress.tsv` (`%LOCALAPPDATA%` on Windows).

## Speed

Main levels 1 to 18, played in full by the bot at 2880x1800 without a window, on
a laptop on battery in power saving mode:

| GPU | Average per frame | Slowest frame |
|---|---|---|
| GeForce RTX 4060 Laptop, levels 1 to 18 | 0.24 to 0.70 ms | 7.4 ms |
| Radeon 780M (integrated), levels 1, 12, 16, 18 | 1.40 to 1.57 ms | 16.5 ms |

A 120 Hz screen leaves 8.3 ms per frame. Measure it yourself with
`ferrohop bench-run <width> <height> <files>`.

## What is missing

- Many objects from version 2.0 on. Levels that need them are marked in the
  menu ("49% drawn") and usually cannot be beaten. This includes main levels
  19 to 22.
- Platformer levels, icon selection, sound effects, particles placed in levels,
  some newer triggers
- Online features. They are left out on purpose, see [LEGAL.md](LEGAL.md).
- macOS save files

Movement values are estimates made by watching, not taken from game code. It
will not feel exactly the same everywhere. Reports about that are very welcome.

## Tools

```sh
ferrohop play <file> [level]     # .gmd, .dat or level string
ferrohop info <file>             # list the levels in a file
ferrohop film demo <folder>      # pictures of the bot playing, for videos
ferrohop film-paths demo <video> # all the ways the bot tries, needs ffmpeg
ferrohop fairness <file> [level] # how exactly the button has to be pressed
ferrohop bench <file> [level]
ferrohop help
cargo run --release -p ferrohop-game --example solve -- <files>   # the bot
```

## How it is built

| Crate | |
|---|---|
| `crates/level` | reads level data and save files |
| `crates/game` | movement, collisions, triggers, at 240 steps per second; the bot |
| `crates/render` | draws levels with [wgpu](https://wgpu.rs) |
| `crates/app` | window, menu, sound, progress |

Contributions are welcome, see [CONTRIBUTING.md](CONTRIBUTING.md).

Written with the help of AI (Claude). License: [MIT](LICENSE), see also
[NOTICE](NOTICE).
