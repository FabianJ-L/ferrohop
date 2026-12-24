use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use ferrohop_game::Env;
use ferrohop_level::{Class, Hsv, Level, Object, Role, object_type};

use crate::assets::{Assets, Frame, glow_name, placeholder};

const BIN_WIDTH: f32 = 120.0;
/// Sprites wider than this many bins are checked on their own instead.
const MAX_BINS: i64 = 32;

const CHANNELS: usize = 1200;
const OBJECT: u32 = 1004;
/// Light version of the background colour.
const LIGHT: usize = 1007;
const WHITE: usize = CHANNELS;
const BLACK: usize = CHANNELS + 1;
/// Black that lets half of the background through.
const SHADE: usize = CHANNELS + 2;
/// First colour slot for objects with their own colour shift.
const SHIFTED: usize = CHANNELS + 3;
/// Colour slots must fit into 16 bits.
const MAX_SLOTS: usize = 1 << 16;

/// Property of objects without a glow.
const NO_GLOW: u32 = 96;

/// Instead of a turning speed: the sprite grows and shrinks.
const PULSE: u32 = 2;

const DEFAULT_LAYER: i32 = 5;
/// The player is drawn above this layer and everything below it.
const PLAYER_LAYER: i32 = 4;

/// Sprite as the shader sees it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub(crate) struct GpuSprite {
    origin: [f32; 2],
    offset: [f32; 2],
    axis_x: [f32; 2],
    axis_y: [f32; 2],
    uv: [u16; 4],
    look: u32,
    unused: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, PartialEq)]
pub(crate) struct GpuColor {
    rgba: [f32; 4],
    additive: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Default)]
pub(crate) struct GpuState {
    position: [f32; 2],
    /// Cosine and sine of the clockwise turn.
    turn: [f32; 2],
    opacity: [f32; 4],
    glow: [f32; 4],
}

/// Object that can move, fade or vanish.
struct Moving {
    body: u32,
    rotation: f32,
    reach: f32,
    sprites: Vec<u32>,
}

/// A level prepared for drawing.
pub struct Scene {
    /// In drawing order, back to front.
    pub(crate) sprites: Vec<GpuSprite>,
    /// Number of sprites behind the player.
    behind: u32,
    pub(crate) background: u32,
    pub(crate) ground: u32,
    shifts: Vec<(usize, Hsv)>,
    moving: Vec<Moving>,
    bins: Vec<Vec<u32>>,
    first_bin: i64,
    /// Very wide sprites with their left and right edges.
    wide: Vec<(u32, f32, f32)>,
}

/// Visible sprite and the number of its state.
pub(crate) type Item = [u32; 2];

impl Scene {
    pub fn new(level: &Level, assets: &Assets) -> Self {
        let mut slots = Slots { shifts: Vec::new(), known: HashMap::new() };
        let mut found = Vec::new();
        for (i, o) in level.objects.iter().enumerate() {
            add_sprites(o, assets, &mut slots, |depth, sprite| {
                let kind = object_type(o.id);
                let layer = o.z_layer.filter(|l| *l != 0);
                let layer = layer.or(kind.map(|k| k.z_layer)).unwrap_or(DEFAULT_LAYER);
                let order = o.z_order.filter(|z| *z != 0);
                let order = order.or(kind.map(|k| k.z_order)).unwrap_or(0);
                let (layer, order) = match depth {
                    Depth::Normal => (layer, order),
                    Depth::BehindPlayer => (layer.min(PLAYER_LAYER), order),
                    Depth::Glow => (layer, i32::MIN),
                };
                found.push(((layer, order), i as u32, sprite));
            });
        }
        // Stable: objects on the same layer keep the order of the file.
        found.sort_by_key(|(key, ..)| *key);
        let behind = found.partition_point(|((layer, _), ..)| *layer <= PLAYER_LAYER) as u32;

        let mut moving: HashMap<u32, Moving> = HashMap::new();
        for body in Env::new(level).changing() {
            let rotation = level.objects[body as usize].rotation;
            moving.insert(body, Moving { body, rotation, reach: 0.0, sprites: Vec::new() });
        }
        let mut ranges = Vec::new();
        let mut wide = Vec::new();
        for (i, (_, body, sprite)) in found.iter().enumerate() {
            let i = i as u32;
            let reach = sprite.reach();
            if let Some(m) = moving.get_mut(body) {
                m.reach = m.reach.max(reach);
                m.sprites.push(i);
                continue;
            }
            let (left, right) = (sprite.origin[0] - reach, sprite.origin[0] + reach);
            let (first, last) = (bin(left), bin(right));
            if last - first >= MAX_BINS {
                wide.push((i, left, right));
            } else {
                ranges.push((i, first, last, left, right));
            }
        }
        // Positions come from the file: keep absurd ones out of the grid, so
        // that a single stray object cannot make it huge.
        let limit = 4 * ranges.len() as i64 + 100_000;
        ranges.retain(|&(i, first, last, left, right)| {
            let fits = first > -limit && last < limit;
            if !fits {
                wide.push((i, left, right));
            }
            fits
        });

        let first_bin = ranges.iter().map(|r| r.1).min().unwrap_or(0);
        let last_bin = ranges.iter().map(|r| r.2).max().unwrap_or(-1);
        let mut bins = vec![Vec::new(); (last_bin - first_bin + 1).max(0) as usize];
        for (i, first, last, ..) in ranges {
            for b in first..=last {
                bins[(b - first_bin) as usize].push(i);
            }
        }
        let mut moving: Vec<_> = moving.into_values().filter(|m| !m.sprites.is_empty()).collect();
        moving.sort_by_key(|m| m.body);
        let setting = |key: &str| level.settings.get(key).and_then(|v| v.parse().ok()).unwrap_or(1);
        Self {
            sprites: found.into_iter().map(|(.., sprite)| sprite).collect(),
            behind,
            background: setting("kA6"),
            ground: setting("kA7"),
            shifts: slots.shifts,
            moving,
            bins,
            first_bin,
            wide,
        }
    }

    pub fn sprite_count(&self) -> usize {
        self.sprites.len()
    }

    pub(crate) fn has_moving(&self) -> bool {
        !self.moving.is_empty()
    }

    /// Left edge of the part with the most sprites, for benchmarks.
    pub fn densest_x(&self) -> f32 {
        let densest =
            (0..self.bins.len()).max_by_key(|&i| (self.bins[i].len(), std::cmp::Reverse(i)));
        (densest.unwrap_or(0) as i64 + self.first_bin) as f32 * BIN_WIDTH
    }

    /// Range of bins the given section touches. As long as it stays the same,
    /// so does the result of [`Self::visible`].
    pub(crate) fn section(left: f32, right: f32) -> (i64, i64) {
        (bin(left), bin(right))
    }

    /// Resting sprites in a section, in drawing order.
    pub(crate) fn visible(&self, (first, last): (i64, i64), out: &mut Vec<Item>) {
        out.clear();
        let end = self.first_bin + self.bins.len() as i64;
        for b in first.max(self.first_bin)..(last + 1).min(end) {
            out.extend(self.bins[(b - self.first_bin) as usize].iter().map(|&i| [i, 0]));
        }
        let (left, right) = (first as f32 * BIN_WIDTH, (last + 1) as f32 * BIN_WIDTH);
        out.extend(self.wide.iter().filter(|w| w.1 <= right && w.2 >= left).map(|w| [w.0, 0]));
        out.sort_unstable();
        out.dedup();
    }

    /// Adds the visible moving sprites and their states.
    pub(crate) fn add_moving(
        &self,
        env: &Env,
        (left, right): (f32, f32),
        items: &mut Vec<Item>,
        states: &mut Vec<GpuState>,
    ) {
        states.clear();
        states.push(GpuState::default());
        for m in &self.moving {
            let pose = env.pose(m.body);
            if pose.x + m.reach < left || pose.x - m.reach > right {
                continue;
            }
            let opacity = env.opacity(m.body);
            if opacity <= 0.0 {
                continue;
            }
            let number = states.len() as u32;
            let (sin, cos) = (pose.rotation - m.rotation).to_radians().sin_cos();
            states.push(GpuState {
                position: [pose.x, pose.y],
                turn: [cos, sin],
                opacity: [opacity; 4],
                glow: env.glow(m.body),
            });
            items.extend(m.sprites.iter().map(|&i| [i, number]));
        }
        if states.len() > 1 {
            // Two sorted parts, which this sort merges quickly.
            items.sort();
        }
    }

    /// How many of the given items are drawn before the player.
    pub(crate) fn split(&self, items: &[Item]) -> u32 {
        items.partition_point(|i| i[0] < self.behind) as u32
    }

    pub(crate) fn colors(&self, env: &Env) -> Vec<GpuColor> {
        let gpu = |rgba, additive| GpuColor { rgba, additive: [f32::from(u8::from(additive)); 4] };
        let base = env.colors();
        let mut out: Vec<_> = base.iter().map(|(rgba, additive)| gpu(*rgba, *additive)).collect();
        out.push(gpu([1.0; 4], false));
        out.push(gpu([0.0, 0.0, 0.0, 1.0], false));
        out.push(gpu([0.0, 0.0, 0.0, 0.51], false));
        for (channel, hsv) in &self.shifts {
            let ([r, g, b, opacity], additive) = base[*channel];
            let [r, g, b] = hsv.apply([r, g, b]);
            out.push(gpu([r, g, b, opacity], additive));
        }
        out
    }
}

/// Hands out colour slots for channels with a colour shift.
struct Slots {
    shifts: Vec<(usize, Hsv)>,
    known: HashMap<(usize, String), usize>,
}

impl Slots {
    fn get(&mut self, channel: u32, shift: Option<&str>) -> usize {
        let valid = channel != 0 && (channel as usize) < CHANNELS;
        let channel = if valid { channel } else { OBJECT } as usize;
        let Some((text, hsv)) = shift.and_then(|t| Some((t, Hsv::parse(t)?))) else {
            return channel;
        };
        if hsv == Hsv::default() || SHIFTED + self.shifts.len() >= MAX_SLOTS {
            return channel;
        }
        *self.known.entry((channel, text.to_owned())).or_insert_with(|| {
            self.shifts.push((channel, hsv));
            SHIFTED + self.shifts.len() - 1
        })
    }
}

fn add_sprites(
    o: &Object,
    assets: &Assets,
    slots: &mut Slots,
    mut add: impl FnMut(Depth, GpuSprite),
) {
    let kind = object_type(o.id);
    let shift = |flag, key| o.property(key).filter(|_| o.flag(flag));
    let main = o.main_color.filter(|c| *c != 0).or(kind.map(|k| k.main)).unwrap_or(OBJECT);
    let detail = o.detail_color.filter(|c| *c != 0).or(kind.map(|k| k.detail)).unwrap_or(1);
    let main = slots.get(main, shift(41, 43));
    let detail = slots.get(detail, shift(42, 44));

    if !assets.is_original() {
        let Some(name) = placeholder(o) else { return };
        let Some(frame) = assets.frame(name) else { return };
        let scale = match name {
            "#portal" => (1.0, 3.0),
            _ => kind.map_or((1.0, 1.0), |k| (k.width / 30.0, k.height / 30.0)),
        };
        let place = Place { scale, ..Place::default() };
        add(Depth::Normal, GpuSprite::new(o, frame, place, main, 0));
        if let (Some(border), "#block") = (assets.frame("#frame"), name) {
            add(Depth::Normal, GpuSprite::new(o, border, place, detail, 0));
        }
        return;
    }
    let Some(kind) = kind else { return };
    // Saws turn, half of them the other way.
    let spin = match kind.class {
        Class::Saw if o.flip_x => 3,
        Class::Saw => 1,
        _ => 0,
    };
    let glows = matches!(kind.class, Class::Solid | Class::Slope | Class::Hazard | Class::Saw)
        && !o.flag(NO_GLOW);
    for part in &kind.parts {
        let Some(frame) = assets.frame(part.frame) else { continue };
        let spin = if part.frame.starts_with("rod_ball") { PULSE } else { spin };
        let slot = match part.role {
            Role::None => WHITE,
            Role::Black => BLACK,
            Role::Shade => SHADE,
            Role::Main => main,
            Role::Detail => detail,
        };
        let glow = if glows { assets.frame(&glow_name(part.frame)) } else { None };
        let plain = part.frame == "@";
        let size = if plain { (kind.width / 8.0, kind.height / 8.0) } else { (1.0, 1.0) };
        // Symmetric pictures are stored as a half or a quarter.
        for (mx, my) in [(1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
            if (mx < 0.0 && !part.mirror.0) || (my < 0.0 && !part.mirror.1) {
                continue;
            }
            // Only mirrored graphics need the offset from the sheet. For whole
            // ones the object table already contains it.
            let middle = if part.mirror.0 { frame.offset } else { (0.0, 0.0) };
            let mx = if part.flipped { -mx } else { mx };
            let place = Place {
                offset: (part.dx, part.dy),
                rotation: part.rotation,
                scale: (size.0 * mx, size.1 * my),
                middle,
            };
            let depth = if part.behind { Depth::BehindPlayer } else { Depth::Normal };
            add(depth, GpuSprite::new(o, frame, place, slot, spin));
            if let Some(glow) = glow {
                let x = middle.0 + glow.offset.0 - frame.offset.0;
                let y = middle.1 + glow.offset.1 - frame.offset.1;
                let place = Place { middle: (x, y), ..place };
                add(Depth::Glow, GpuSprite::new(o, glow, place, LIGHT, spin));
            }
        }
    }
}

/// How a sprite is sorted into the layers.
#[derive(Clone, Copy)]
enum Depth {
    Normal,
    BehindPlayer,
    /// Behind everything else on the layer, so that it only shows around the outside.
    Glow,
}

/// Where a part sits within its object.
#[derive(Clone, Copy)]
struct Place {
    offset: (f32, f32),
    rotation: f32,
    scale: (f32, f32),
    /// Middle of the graphic before scaling and turning.
    middle: (f32, f32),
}

impl Default for Place {
    fn default() -> Self {
        Self { offset: (0.0, 0.0), rotation: 0.0, scale: (1.0, 1.0), middle: (0.0, 0.0) }
    }
}

impl GpuSprite {
    fn new(o: &Object, frame: &Frame, place: Place, slot: usize, spin: u32) -> Self {
        let turn = |(x, y): (f32, f32), degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            (cos * x + sin * y, -sin * x + cos * y)
        };
        let part = |x: f32, y: f32| turn((x * place.scale.0, y * place.scale.1), place.rotation);
        let whole = |(x, y): (f32, f32)| {
            let x = x * o.scale_x * if o.flip_x { -1.0 } else { 1.0 };
            let y = y * o.scale_y * if o.flip_y { -1.0 } else { 1.0 };
            let (x, y) = turn((x, y), o.rotation);
            [x, y]
        };
        let middle = part(place.middle.0, place.middle.1);
        Self {
            origin: [o.x, o.y],
            offset: whole((middle.0 + place.offset.0, middle.1 + place.offset.1)),
            axis_x: whole(part(frame.size.0 / 2.0, 0.0)),
            axis_y: whole(part(0.0, frame.size.1 / 2.0)),
            uv: frame.uv.map(|v| (v * 65535.0).round() as u16),
            look: slot as u32 | frame.layer << 16 | spin << 20,
            unused: 0,
        }
    }

    /// Distance from the middle of the object to the farthest corner.
    fn reach(&self) -> f32 {
        let length = |v: [f32; 2]| v[0].hypot(v[1]);
        length(self.offset) + length(self.axis_x) + length(self.axis_y)
    }
}

fn bin(x: f32) -> i64 {
    (x / BIN_WIDTH).floor() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str) -> Scene {
        Scene::new(&Level::parse(text), &Assets::builtin())
    }

    fn visible(scene: &Scene, left: f32, right: f32) -> Vec<Item> {
        let mut out = Vec::new();
        scene.visible(Scene::section(left, right), &mut out);
        out
    }

    #[test]
    fn finds_exactly_what_a_full_search_finds() {
        let mut text = String::from(";");
        for i in 0..5000 {
            let x = (i * 7919) % 30000 - 500;
            let (scale, turn) = (1 + i % 40, i % 360);
            text += &format!("1,8,2,{x},3,0,32,{scale},6,{turn},24,{};", i % 5);
        }
        text += "1,8,2,100,3,0,32,900;1,8,2,1e30,3,0;1,8,2,-1e30,3,0;";
        let scene = load(&text);
        assert!(!scene.wide.is_empty());
        for left in (-1000..31000).step_by(333) {
            let (left, right) = (left as f32, left as f32 + 570.0);
            let found = visible(&scene, left, right);
            assert!(found.is_sorted_by(|a, b| a < b), "not in drawing order");
            for (i, o) in scene.sprites.iter().enumerate() {
                let (l, r) = (o.origin[0] - o.reach(), o.origin[0] + o.reach());
                if l <= right && r >= left {
                    assert!(found.binary_search(&[i as u32, 0]).is_ok(), "object {i} is missing");
                }
            }
        }
    }

    #[test]
    fn sorts_by_layer_then_order_then_file_position() {
        let scene = load(
            ";1,8,2,1,3,0,24,7;1,8,2,2,3,0,24,5,25,9;1,8,2,3,3,0,24,5,25,-1;1,8,2,4,3,0,24,5,25,-1;",
        );
        let x: Vec<_> = scene.sprites.iter().map(|o| o.origin[0]).collect();
        assert_eq!(x, [3.0, 4.0, 2.0, 1.0]);
    }

    #[test]
    fn stray_objects_and_color_cycles_are_harmless() {
        let scene = load(
            "kS38,6_1_9_2|6_2_9_1|6_99999;1,8,2,1e38,3,0;1,8,2,0,3,0,21,4000000000;1,901,2,0,3,0;",
        );
        assert_eq!(scene.sprite_count(), 2);
        assert_eq!(visible(&scene, -100.0, 100.0).len(), 1);
        assert_eq!(load("").sprite_count(), 0);
    }
}
