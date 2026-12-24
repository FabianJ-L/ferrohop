//! Graphics: read from an installed copy of the game, or simple shapes of our
//! own if there is none. Nothing is ever written to disk.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use ferrohop_level::{Object, all_object_types};
use quick_xml::events::Event;

use crate::{Error, builtin};

pub(crate) const ATLAS: u32 = 4096;
/// Empty space around each graphic, so that smaller versions do not mix.
const GAP: u32 = 8;

/// Picture with premultiplied alpha.
#[derive(Clone)]
pub(crate) struct Image {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Name of the soft light around a graphic.
pub(crate) fn glow_name(frame: &str) -> String {
    format!("{frame}_glow")
}

/// Place of a graphic in the atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Left, top, right and bottom edge, from 0 to 1.
    pub(crate) uv: [f32; 4],
    pub(crate) layer: u32,
    /// In level units.
    pub size: (f32, f32),
    pub(crate) offset: (f32, f32),
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Glyph {
    pub advance: f32,
    pub left: f32,
    pub top: f32,
}

pub struct Assets {
    directory: Option<PathBuf>,
    pub(crate) layers: Vec<Image>,
    frames: HashMap<String, Frame>,
    glyphs: HashMap<char, Glyph>,
}

/// Graphic that waits for its place in the atlas.
pub(crate) struct Piece {
    pub name: String,
    pub image: Image,
    pub offset: (f32, f32),
    /// Pixels per level unit.
    pub density: f32,
}

impl Assets {
    /// Shapes made for this project. Enough to test and to show a level.
    pub fn builtin() -> Self {
        let (mut pieces, mut glyphs) = (shapes(), HashMap::new());
        builtin::font(&mut pieces, &mut glyphs);
        Self::pack(pieces, glyphs, None)
    }

    /// Reads the graphics from the `Resources` folder of the game.
    pub fn load(directory: &Path) -> Result<Self, Error> {
        let mut wanted: HashSet<String> = HashSet::new();
        for kind in all_object_types() {
            wanted.extend(kind.parts.iter().map(|p| p.frame.to_owned()));
            wanted.extend(kind.parts.iter().map(|p| glow_name(p.frame)));
        }
        let icons = ["player", "ship", "player_ball", "bird", "dart", "robot", "spider", "swing"];
        let mut sheets: Vec<String> =
            ["GJ_GameSheet", "GJ_GameSheet02", "GJ_GameSheetGlow"].map(String::from).into();
        sheets.extend(icons.iter().map(|i| format!("icons/{i}_01")));

        let mut pieces = shapes();
        let mut glyphs = HashMap::new();
        let results: Vec<Result<Vec<Piece>, Error>> = std::thread::scope(|scope| {
            let wanted = &wanted;
            let load = |sheet: &'_ String| {
                let sheet = sheet.clone();
                scope.spawn(move || read_sheet(directory, &sheet, wanted))
            };
            let threads: Vec<_> = sheets.iter().map(load).collect();
            threads
                .into_iter()
                .map(|t| t.join().unwrap_or_else(|_| Err("cannot read a sheet".into())))
                .collect()
        });
        for (sheet, result) in sheets.iter().zip(results) {
            match result {
                Ok(new) => pieces.extend(new),
                Err(e) if sheet.starts_with("icons/") => eprintln!("{sheet}: {e}"),
                Err(e) => return Err(format!("{}: {sheet}: {e}", directory.display()).into()),
            }
        }
        read_font(directory, &mut pieces, &mut glyphs)?;
        Ok(Self::pack(pieces, glyphs, Some(directory.to_owned())))
    }

    /// Whether the graphics come from the game.
    pub fn is_original(&self) -> bool {
        self.directory.is_some()
    }

    pub fn frame(&self, name: &str) -> Option<&Frame> {
        self.frames.get(name)
    }

    /// Glyphs of a text as frame, left edge and vertical middle, and its width.
    /// At size 1, a line is 32 units high.
    pub fn text(&self, text: &str) -> (Vec<(Frame, f32, f32)>, f32) {
        let mut x = 0.0;
        let mut out = Vec::new();
        for c in text.chars() {
            let known = self.glyphs.get(&c).or_else(|| self.glyphs.get(&'?'));
            let Some(glyph) = known.copied() else { continue };
            if let Some(f) = self.frames.get(&glyph_name(c)) {
                out.push((*f, x + glyph.left, 16.0 - glyph.top - f.size.1 / 2.0));
            }
            x += glyph.advance;
        }
        (out, x)
    }

    /// Reads a picture that fills the background or ground.
    pub(crate) fn tile(&self, kind: &str, number: u32) -> Image {
        let plain = || Image { width: 1, height: 1, data: vec![255; 4] };
        let Some(directory) = &self.directory else { return builtin::tile(kind) };
        let read = |n: u32| read_image(directory, &format!("{kind}_{n:02}_001"), "png").ok();
        read(number.max(1)).or_else(|| read(1)).map_or_else(plain, |(image, _)| image)
    }

    fn pack(
        mut pieces: Vec<Piece>,
        glyphs: HashMap<char, Glyph>,
        directory: Option<PathBuf>,
    ) -> Self {
        pieces.sort_by_key(|p| std::cmp::Reverse(p.image.height));
        let blank =
            || Image { width: ATLAS, height: ATLAS, data: vec![0; (ATLAS * ATLAS * 4) as usize] };
        let mut layers = vec![blank()];
        let mut frames = HashMap::new();
        let (mut x, mut y, mut row) = (GAP, GAP, 0);
        for piece in pieces {
            let (w, h) = (piece.image.width, piece.image.height);
            if w + 2 * GAP > ATLAS || h + 2 * GAP > ATLAS || w == 0 || h == 0 {
                continue;
            }
            if x + w + GAP > ATLAS {
                (x, y, row) = (GAP, y + row + GAP, 0);
            }
            if y + h + GAP > ATLAS {
                layers.push(blank());
                (x, y, row) = (GAP, GAP, 0);
            }
            let layer = layers.len() - 1;
            let target = &mut layers[layer].data;
            for line in 0..h {
                let from = (line * w * 4) as usize;
                let to = (((y + line) * ATLAS + x) * 4) as usize;
                let length = (w * 4) as usize;
                target[to..to + length].copy_from_slice(&piece.image.data[from..from + length]);
            }
            // Rectangles are stretched a lot, so stay away from their soft edge.
            let inset = if piece.name == "@" { 4 } else { 0 };
            let uv = [x + inset, y + inset, x + w - inset, y + h - inset]
                .map(|v| v as f32 / ATLAS as f32);
            let size = (w as f32 / piece.density, h as f32 / piece.density);
            let offset = (piece.offset.0 / piece.density, piece.offset.1 / piece.density);
            frames.insert(piece.name, Frame { uv, layer: layer as u32, size, offset });
            x += w + GAP;
            row = row.max(h);
        }
        Self { directory, layers, frames, glyphs }
    }
}

/// Our own shape for an object, used without the graphics of the game.
pub(crate) fn placeholder(o: &Object) -> Option<&'static str> {
    use ferrohop_level::Class;
    Some(match o.id {
        36 | 84 | 141 | 1022 | 1330 | 1333 | 1704 | 1751 | 142 => "#orb",
        10..=13 | 45..=47 | 99 | 101 | 111 | 286 | 287 | 660 | 745 | 747 | 1331 | 1933 => "#portal",
        200..=203 | 1334 => "#portal",
        _ => match ferrohop_level::object_type(o.id).map(|k| k.class) {
            Some(Class::Trigger) => return None,
            Some(Class::Hazard) => "#spike",
            Some(Class::Saw) => "#orb",
            Some(Class::Slope) => "#slope",
            Some(_) => "#block",
            None => match o.id {
                22..=34
                | 55..=59
                | 104
                | 105
                | 221
                | 717
                | 718
                | 743
                | 744
                | 899..=901
                | 915
                | 1006
                | 1007
                | 1049
                | 1268
                | 1346
                | 1347
                | 1520
                | 1585
                | 1595
                | 1611
                | 1616
                | 1811..=1819 => return None,
                _ => "#block",
            },
        },
    })
}

/// Draws a white shape of 30 units. `f` is negative inside, in units.
fn shape(name: &str, f: impl Fn(f32, f32) -> f32) -> Piece {
    const SIZE: u32 = 128;
    let scale = 32.0 / SIZE as f32;
    let mut data = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = (x as f32 + 0.5) * scale - 16.0;
            let py = 16.0 - (y as f32 + 0.5) * scale;
            let inside = (0.5 - f(px, py) / scale).clamp(0.0, 1.0);
            data.extend([(inside * 255.0).round() as u8; 4]);
        }
    }
    let image = Image { width: SIZE, height: SIZE, data };
    Piece { name: name.into(), image, offset: (0.0, 0.0), density: 4.0 }
}

fn shapes() -> Vec<Piece> {
    let square = |x: f32, y: f32| x.abs().max(y.abs()) - 15.0;
    vec![
        Piece {
            name: "@".into(),
            image: Image { width: 8, height: 8, data: vec![255; 256] },
            offset: (0.0, 0.0),
            density: 1.0,
        },
        shape("#block", square),
        shape("#frame", move |x, y| square(x, y).max(-1.5 - square(x, y))),
        shape("#spike", |x, y| (-y - 15.0).max((2.0 * x.abs() + y - 15.0) / 2.236)),
        shape("#slope", move |x, y| square(x, y).max((y - x) / 1.414)),
        shape("#orb", |x, y| x.hypot(y) - 14.0),
        shape("#ring", |x, y| (x.hypot(y) - 14.0).abs() - 1.0),
        shape("#portal", |x, y| (x.hypot(y) - 12.5).abs() - 2.5),
        shape("#glow", |x, y| (x.hypot(y) / 15.0).powf(0.7) * 0.25 - 0.125),
    ]
}

fn read_image(directory: &Path, name: &str, ending: &str) -> Result<(Image, f32), Error> {
    // Best quality first.
    for (suffix, density) in [("-uhd", 4.0), ("-hd", 2.0), ("", 1.0)] {
        let path = directory.join(format!("{name}{suffix}.{ending}"));
        if path.is_file() {
            return Ok((decode(&path)?, density));
        }
    }
    Err(format!("{name}.{ending} is missing").into())
}

fn decode(path: &Path) -> Result<Image, Error> {
    let file = std::io::BufReader::new(std::fs::File::open(path)?);
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info()?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("picture is too large")?];
    let info = reader.next_frame(&mut data)?;
    data.truncate(info.buffer_size());
    if info.color_type == png::ColorType::GrayscaleAlpha {
        data = data.as_chunks::<2>().0.iter().flat_map(|p| [p[0], p[0], p[0], p[1]]).collect();
    }
    for p in data.as_chunks_mut::<4>().0 {
        let alpha = u16::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
        }
    }
    Ok(Image { width: info.width, height: info.height, data })
}

#[derive(Default)]
struct Entry {
    name: String,
    rect: Vec<i64>,
    offset: Vec<f32>,
    rotated: bool,
}

/// Numbers from texts like `{{2,3},{40,50}}`.
fn numbers<T: std::str::FromStr>(text: &str) -> Vec<T> {
    text.split(['{', '}', ',']).filter_map(|n| n.trim().parse().ok()).collect()
}

fn read_entries(text: &str) -> Result<Vec<Entry>, Error> {
    let mut reader = quick_xml::Reader::from_str(text);
    let (mut tag, mut key) = (String::new(), String::new());
    let mut entries: Vec<Entry> = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) => tag = e.name().as_ref().to_owned(),
            Event::End(_) => tag.clear(),
            Event::Text(t) if tag == "key" => {
                key = t.to_string();
                if key.ends_with(".png") {
                    let name = key.trim_end_matches(".png");
                    let name = name.strip_suffix("_001").unwrap_or(name).to_owned();
                    entries.push(Entry { name, ..Default::default() });
                }
            }
            Event::Text(t) if tag == "string" => {
                if let Some(entry) = entries.last_mut() {
                    match key.as_str() {
                        "textureRect" => entry.rect = numbers(&t),
                        "spriteOffset" => entry.offset = numbers(&t),
                        _ => {}
                    }
                }
            }
            Event::Empty(e) if key == "textureRotated" => {
                if let Some(entry) = entries.last_mut() {
                    entry.rotated = e.name().as_ref() == "true";
                }
            }
            Event::Eof => return Ok(entries),
            _ => {}
        }
    }
}

fn read_sheet(directory: &Path, name: &str, wanted: &HashSet<String>) -> Result<Vec<Piece>, Error> {
    let (sheet, density) = read_image(directory, name, "png")?;
    let suffix = match density {
        4.0 => "-uhd",
        2.0 => "-hd",
        _ => "",
    };
    let text = std::fs::read_to_string(directory.join(format!("{name}{suffix}.plist")))?;
    let mut pieces = Vec::new();
    for entry in read_entries(&text)? {
        if !name.starts_with("icons/") && !wanted.contains(entry.name.as_str()) {
            continue;
        }
        if let Some(image) = cut(&sheet, &entry) {
            let offset = match entry.offset[..] {
                [x, y] => (x, y),
                _ => (0.0, 0.0),
            };
            pieces.push(Piece { name: entry.name, image, offset, density });
        }
    }
    Ok(pieces)
}

/// Copies a graphic out of its sheet and turns it upright.
fn cut(sheet: &Image, entry: &Entry) -> Option<Image> {
    let &[left, top, width, height] = &entry.rect[..] else { return None };
    let (w, h) = if entry.rotated { (height, width) } else { (width, height) };
    if left < 0
        || top < 0
        || width < 1
        || height < 1
        || left.checked_add(w)? > i64::from(sheet.width)
        || top.checked_add(h)? > i64::from(sheet.height)
    {
        return None;
    }
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) =
                if entry.rotated { (left + height - 1 - y, top + x) } else { (left + x, top + y) };
            let i = ((sy * i64::from(sheet.width) + sx) * 4) as usize;
            data.extend_from_slice(&sheet.data[i..i + 4]);
        }
    }
    Some(Image { width: width as u32, height: height as u32, data })
}

pub(crate) fn glyph_name(c: char) -> String {
    format!("font {}", c as u32)
}

fn read_font(
    directory: &Path,
    pieces: &mut Vec<Piece>,
    glyphs: &mut HashMap<char, Glyph>,
) -> Result<(), Error> {
    let (sheet, density) = read_image(directory, "bigFont", "png")?;
    let suffix = if density == 4.0 { "-uhd" } else { "-hd" };
    let text = std::fs::read_to_string(directory.join(format!("bigFont{suffix}.fnt")))?;
    for line in text.lines().filter(|l| l.starts_with("char ")) {
        let value = |key: &str| -> Option<i64> {
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
        };
        let get = |key| value(key).unwrap_or(0);
        let Some(c) = value("id").and_then(|id| char::from_u32(id as u32)) else { continue };
        let units = |key| get(key) as f32 / density;
        glyphs.insert(
            c,
            Glyph { advance: units("xadvance"), left: units("xoffset"), top: units("yoffset") },
        );
        let rect = vec![get("x"), get("y"), get("width"), get("height")];
        if let Some(image) = cut(&sheet, &Entry { rect, ..Default::default() }) {
            pieces.push(Piece { name: glyph_name(c), image, offset: (0.0, 0.0), density });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_and_turns_graphics() {
        // 3x2 picture, stored turned clockwise: a b c over d e f.
        let stored = b"daebfc";
        let data = stored.iter().flat_map(|c| [*c; 4]).collect();
        let sheet = Image { width: 2, height: 3, data };
        let entry = Entry { rect: vec![0, 0, 3, 2], rotated: true, ..Default::default() };
        let image = cut(&sheet, &entry).unwrap();
        let letters: Vec<u8> = image.data.iter().step_by(4).copied().collect();
        assert_eq!(letters, b"abcdef");
        // Damaged files must not cause reads outside the sheet.
        for rect in [vec![], vec![1, 0, 3, 2], vec![-1, 0, 1, 1], vec![0, 0, i64::MAX, 1]] {
            assert!(cut(&sheet, &Entry { rect, ..Default::default() }).is_none());
        }
    }

    #[test]
    fn reads_sheet_descriptions() {
        let text = "<plist><dict><key>frames</key><dict><key>a_001.png</key><dict>\
            <key>spriteOffset</key><string>{-1.5,2}</string><key>textureRect</key>\
            <string>{{3,4},{5,6}}</string><key>textureRotated</key><true/></dict></dict></dict></plist>";
        let entries = read_entries(text).unwrap();
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!((e.name.as_str(), e.rotated), ("a", true));
        assert_eq!((&e.rect[..], &e.offset[..]), (&[3, 4, 5, 6][..], &[-1.5, 2.0][..]));
    }

    #[test]
    fn places_pieces_without_overlap() {
        let assets = Assets::builtin();
        let frames: Vec<_> = assets.frames.values().collect();
        for (i, a) in frames.iter().enumerate() {
            for b in &frames[i + 1..] {
                let apart = a.layer != b.layer
                    || a.uv[2] <= b.uv[0]
                    || b.uv[2] <= a.uv[0]
                    || a.uv[3] <= b.uv[1]
                    || b.uv[3] <= a.uv[1];
                assert!(apart, "{a:?} {b:?}");
            }
        }
    }
}
