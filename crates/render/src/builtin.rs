//! Our own simple graphics, used when the original game is not installed.

use std::collections::HashMap;

use crate::assets::{Glyph, Image, Piece, glyph_name};

/// Rows of each letter from top to bottom, three pixels per octal digit.
const FONT: &str = "A25755 B65656 C34443 D65556 E74647 F74644 G34553 H55755 I72227 J11152 K55655 \
    L44447 M57755 N65555 O25552 P65644 Q25563 R65655 S34216 T72222 U55557 V55522 W55775 X55255 \
    Y55222 Z71247 025552 126227 261247 361216 455711 574616 634652 771222 825252 925316 -00700 \
    +02720 .00002 ,00024 !22202 /11244 %51245 :02020 (24442 )42224 ?61202 '22000";
const PIXEL: u32 = 6;

/// Letters like those of old game consoles. Small ones look like large ones.
pub(crate) fn font(pieces: &mut Vec<Piece>, glyphs: &mut HashMap<char, Glyph>) {
    for entry in FONT.split_whitespace() {
        let mut parts = entry.chars();
        let Some(letter) = parts.next() else { continue };
        let rows: Vec<u32> = parts.filter_map(|c| c.to_digit(8)).collect();
        // A dark edge of one unit keeps the text readable everywhere.
        let (width, height) = (3 * PIXEL + 4, 5 * PIXEL + 4);
        let filled = |x: i32, y: i32| {
            let (x, y) = (x - 2, y - 2);
            let (column, row) = (x.div_euclid(PIXEL as i32), y.div_euclid(PIXEL as i32));
            (0..3).contains(&column)
                && rows.get(row as usize).is_some_and(|r| r >> (2 - column) & 1 == 1)
        };
        let mut data = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let near = (-2..=2).any(|dy| (-2..=2).any(|dx| filled(x + dx, y + dy)));
                let light = u8::from(filled(x, y)) * 255;
                data.extend([light, light, light, u8::from(near) * 255]);
            }
        }
        let glyph = Glyph { advance: 21.0, left: 0.0, top: 0.0 };
        for c in [letter, letter.to_ascii_lowercase()] {
            glyphs.insert(c, glyph);
            let image = Image { width, height, data: data.clone() };
            pieces.push(Piece { name: glyph_name(c), image, offset: (0.0, 0.0), density: 1.0 });
            if !letter.is_ascii_alphabetic() {
                break;
            }
        }
    }
    glyphs.insert(' ', Glyph { advance: 14.0, left: 0.0, top: 0.0 });
}

/// Pattern in shades of grey that is coloured by the level.
pub(crate) fn tile(kind: &str) -> Image {
    if kind == "groundSquare" { ground() } else { background() }
}

fn grey(size: u32, f: impl Fn(f32, f32) -> f32) -> Image {
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let part = |v: u32| (v as f32 + 0.5) / size as f32;
            let light = (f(part(x), part(y)).clamp(0.0, 1.0) * 255.0) as u8;
            data.extend([light, light, light, 255]);
        }
    }
    Image { width: size, height: size, data }
}

/// Two rows of mountains below a sky that gets darker upwards. Repeats sideways.
fn background() -> Image {
    grey(512, |x, y| {
        let turn = std::f32::consts::TAU;
        let peaks = |count: f32, shift: f32| ((x * count + shift).fract() * 2.0 - 1.0).abs();
        let sky = 0.35 + 0.55 * y;
        let far = 0.62 - 0.16 * peaks(3.0, 0.2) - 0.05 * (x * turn * 2.0).sin();
        let near = 0.82 - 0.13 * peaks(5.0, 0.6) - 0.04 * (x * turn * 3.0).cos();
        let bands = 0.02 * ((y * 24.0).floor() % 2.0);
        if y > near {
            0.55 + 0.1 * (y - near)
        } else if y > far {
            0.7 + 0.1 * (y - far)
        } else {
            sky + bands
        }
    })
}

/// Slanted plates.
fn ground() -> Image {
    grey(256, |x, y| {
        let slant = (x * 2.0 + y).fract();
        let edge = slant.min(1.0 - slant) < 0.03;
        (if edge { 1.0 } else { 0.78 }) * (1.0 - 0.75 * y)
    })
}
