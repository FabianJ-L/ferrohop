use std::collections::BTreeMap;

use crate::Hsv;
use crate::hsv::OLD_CHANNELS;

/// One placed object. Properties without a field of their own are in `extra`.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    /// Degrees, clockwise.
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub flip_x: bool,
    pub flip_y: bool,
    pub z_layer: Option<i32>,
    pub z_order: Option<i32>,
    pub main_color: Option<u32>,
    pub detail_color: Option<u32>,
    pub groups: Vec<u32>,
    pub extra: Vec<(u32, String)>,
}

impl Object {
    fn parse(text: &str) -> Option<Self> {
        let mut o = Self {
            id: 0,
            x: f32::NAN,
            y: f32::NAN,
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            flip_x: false,
            flip_y: false,
            z_layer: None,
            z_order: None,
            main_color: None,
            detail_color: None,
            groups: Vec::new(),
            extra: Vec::new(),
        };
        for (key, value) in pairs(text, ',') {
            // Start positions also carry level settings, which are not used yet.
            if key.starts_with('k') {
                continue;
            }
            match key.parse().ok()? {
                1 => o.id = value.parse().ok()?,
                2 => o.x = finite(value)?,
                3 => o.y = finite(value)?,
                4 => o.flip_x = value == "1",
                5 => o.flip_y = value == "1",
                6 => o.rotation = finite(value)?,
                21 => o.main_color = channel(value)?,
                22 => o.detail_color = channel(value)?,
                24 => o.z_layer = Some(value.parse().ok()?),
                25 => o.z_order = Some(value.parse().ok()?),
                32 => {
                    o.scale_x = finite(value)?;
                    o.scale_y = o.scale_x;
                }
                128 => o.scale_x = finite(value)?,
                129 => o.scale_y = finite(value)?,
                57 => o.groups = value.split('.').filter_map(|g| g.parse().ok()).collect(),
                key => o.extra.push((key, value.to_owned())),
            }
        }
        (o.id != 0 && !o.x.is_nan() && !o.y.is_nan()).then_some(o)
    }

    /// Property as a number, 0 if it is missing or unreadable.
    pub fn number(&self, key: u32) -> f32 {
        self.property(key).and_then(finite).unwrap_or(0.0)
    }

    pub fn flag(&self, key: u32) -> bool {
        self.property(key) == Some("1")
    }

    pub fn property(&self, key: u32) -> Option<&str> {
        self.extra.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_str())
    }
}

/// Start value of a colour channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub rgb: [u8; 3],
    pub opacity: f32,
    pub blending: bool,
    pub copies: Option<u32>,
    /// 1 or 2 if the channel shows a colour of the player.
    pub player: u8,
    pub hsv: Hsv,
}

impl Color {
    fn parse(text: &str) -> Option<(u32, Self)> {
        let mut channel = None;
        let mut c = Self {
            rgb: [255; 3],
            opacity: 1.0,
            blending: false,
            copies: None,
            player: 0,
            hsv: Hsv::default(),
        };
        for (key, value) in pairs(text, '_') {
            match key {
                "1" => c.rgb[0] = value.parse().ok()?,
                "2" => c.rgb[1] = value.parse().ok()?,
                "3" => c.rgb[2] = value.parse().ok()?,
                "4" => c.player = value.parse().unwrap_or(0),
                "10" => c.hsv = Hsv::parse(value).unwrap_or_default(),
                "5" => c.blending = value == "1",
                "6" => channel = Some(value.parse().ok()?),
                "7" => c.opacity = finite(value)?,
                "9" => c.copies = value.parse().ok().filter(|id| *id != 0),
                _ => {}
            }
        }
        Some((channel?, c))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Level {
    /// Level settings such as `kA2` (game mode), as written in the file.
    pub settings: BTreeMap<String, String>,
    pub colors: BTreeMap<u32, Color>,
    pub objects: Vec<Object>,
    /// Objects and colours that could not be read.
    pub skipped: usize,
}

impl Level {
    /// Parses a plain level string: `settings;object;object;...`
    pub fn parse(text: &str) -> Self {
        let mut level = Self::default();
        let (settings, objects) = text.split_once(';').unwrap_or((text, ""));

        level.settings = pairs(settings, ',').map(|(k, v)| (k.to_owned(), v.to_owned())).collect();
        let colors = level.settings.remove("kS38").unwrap_or_default();
        for color in colors.split('|').filter(|c| !c.is_empty()) {
            match Color::parse(color) {
                Some((channel, color)) => {
                    level.colors.insert(channel, color);
                }
                None => level.skipped += 1,
            }
        }

        for (key, channel) in OLD_CHANNELS {
            let Some(text) = level.settings.remove(key) else { continue };
            match Color::parse(&format!("{text}_6_{channel}")) {
                Some((_, color)) => {
                    level.colors.entry(channel).or_insert(color);
                }
                None => level.skipped += 1,
            }
        }

        for object in objects.split(';').map(str::trim).filter(|o| !o.is_empty()) {
            match Object::parse(object) {
                Some(o) => level.objects.push(o),
                None => level.skipped += 1,
            }
        }
        level
    }

    /// Right edge of the level, in level units (30 per block).
    pub fn length(&self) -> f32 {
        self.objects.iter().map(|o| o.x).fold(0.0, f32::max)
    }
}

pub(crate) fn pairs(text: &str, separator: char) -> impl Iterator<Item = (&str, &str)> {
    let mut parts = text.split(separator);
    std::iter::from_fn(move || Some((parts.next()?, parts.next()?)))
}

/// Colour channel of an object. Zero and negative numbers mean "default".
fn channel(value: &str) -> Option<Option<u32>> {
    let id: i64 = value.parse().ok()?;
    Some(u32::try_from(id).ok().filter(|id| *id != 0))
}

pub(crate) fn finite(value: &str) -> Option<f32> {
    value.parse().ok().filter(|v: &f32| v.is_finite())
}
