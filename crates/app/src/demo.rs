//! A short level of our own. It works without the original game.

use std::fmt::Write;

use ferrohop_level::LevelEntry;

/// Rows from top to bottom, one letter per block. The lowest row is on the ground.
/// `#` block, `^` spike, `v` hanging spike, `o` orb, `_` pad, `S` ship and `C`
/// cube portal, `1` to `4` change the colours.
const PARTS: &[[&str; 9]] = &[
    [
        "                                              ",
        "                                              ",
        "                                              ",
        "                                              ",
        "                                              ",
        "                                              ",
        "                                              ",
        "                                              ",
        "1             ^           ^^          ^     ^^",
    ],
    [
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "                              ###              ",
        "                         #    ###    ###       ",
        "                    #    #    ###    ###       ",
        "               #    #^^^^#^^^^###^^^^###    2  ",
    ],
    [
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "             o              o    o             ",
        "                                               ",
        "           ^^^^^^        ^^^^^^^^^^^^        3 ",
    ],
    [
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "              ######                           ",
        "              ######                           ",
        "              ######         #######           ",
        "         _^^^^######^^^^^    #######     ^     ",
    ],
    [
        "        ################################       ",
        "                 ##      v     ###             ",
        "                 v             ###             ",
        "                                v              ",
        "    S                                    C     ",
        "                                               ",
        "                        ^                      ",
        "             ^          ##             4       ",
        "            ###        ####        ##          ",
    ],
    [
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "                                               ",
        "                   #                           ",
        "              #    #                           ",
        "         #    #    #                           ",
        "    ^    #^^^^#^^^^#^^^^    ^^                 ",
    ],
];

/// Background, ground, blocks, spikes.
const COLORS: [[[u8; 3]; 4]; 4] = [
    [[52, 88, 190], [30, 50, 120], [255, 170, 60], [255, 90, 90]],
    [[120, 60, 170], [64, 30, 100], [90, 220, 255], [255, 210, 80]],
    [[20, 130, 120], [10, 70, 70], [255, 120, 160], [255, 240, 120]],
    [[200, 90, 40], [110, 45, 25], [255, 225, 120], [90, 230, 255]],
];
/// Colour channels in the same order.
const CHANNELS: [u32; 4] = [1000, 1001, 1, 2];

pub fn entry() -> LevelEntry {
    LevelEntry {
        name: "Iron Hills".into(),
        creator: "ferrohop".into(),
        data: data(),
        ..LevelEntry::default()
    }
}

fn data() -> String {
    let mut out = String::from("kS38,");
    for ([r, g, b], channel) in COLORS[0].iter().zip(CHANNELS) {
        let _ = write!(out, "1_{r}_2_{g}_3_{b}_6_{channel}_7_1|");
    }
    out += "1_255_2_255_3_255_6_3_7_1|1_255_2_230_3_90_6_4_7_1,kA2,0,kA4,0;";
    let mut left = 10;
    for part in PARTS {
        for (row, line) in part.iter().rev().enumerate() {
            for (column, letter) in line.chars().enumerate() {
                place(&mut out, letter, (left + column) * 30 + 15, row * 30 + 15);
            }
        }
        left += width(part);
    }
    out
}

fn width(part: &[&str]) -> usize {
    part.iter().map(|line| line.len()).max().unwrap_or(0)
}

fn place(out: &mut String, letter: char, x: usize, y: usize) {
    let object: &str = match letter {
        '#' => "1,1,21,1,22,3",
        '^' => "1,8,21,2",
        'v' => "1,8,21,2,5,1",
        'o' => "1,36,21,4",
        '_' => "1,35,21,4",
        'S' => "1,13,21,4",
        'C' => "1,12,21,4",
        '1'..='4' => {
            let colors = COLORS[letter as usize - '1' as usize];
            for ([r, g, b], channel) in colors.iter().zip(CHANNELS) {
                let _ =
                    write!(out, "1,899,2,{x},3,{y},7,{r},8,{g},9,{b},10,0.6,23,{channel},35,1;");
            }
            return;
        }
        _ => return,
    };
    // Pads lie on the floor.
    let y = if letter == '_' { y - 13 } else { y };
    let _ = write!(out, "{object},2,{x},3,{y};");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_be_beaten() {
        let level = entry().parse().unwrap();
        assert_eq!(level.skipped, 0);
        let report = ferrohop_game::bot::solve(&level, 400);
        assert!(report.finished, "stuck at column {}", report.x / 30.0);
    }
}
