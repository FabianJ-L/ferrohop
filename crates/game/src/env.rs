use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use ferrohop_level::{Class, Hsv, Level, Object, object_type};

const BIN: f32 = 60.0;
const NO_POSE: u32 = u32::MAX;
const CHANNELS: usize = 1200;
/// Default colours of the player's icon.
pub const PLAYER_COLORS: [[f32; 3]; 2] = [[0.49, 1.0, 0.0], [0.0, 1.0, 1.0]];

/// Fixed properties of an object.
#[derive(Debug, Clone)]
pub struct Body {
    pub id: u32,
    pub class: Option<Class>,
    /// Size of the area that can be touched, scaled but not rotated.
    pub half: (f32, f32),
    pub scale: (f32, f32),
    pub start: Pose,
    pub groups: Vec<u16>,
    /// Extra number of the object, such as the exit height of a teleporter.
    pub value: f32,
    pub touchable: bool,
    pose: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
}

#[derive(Debug, Clone, Default)]
struct Trigger {
    x: f32,
    body: u32,
    kind: u32,
    groups: Vec<u16>,
    target: u16,
    other: u16,
    duration: f32,
    easing: u32,
    rate: f32,
    move_by: (f32, f32),
    lock: (bool, bool),
    to_target: bool,
    axis: u8,
    degrees: f32,
    lock_rotation: bool,
    amount: f32,
    activate: bool,
    channel: usize,
    tint_ground: bool,
    color: Paint,
    times: [f32; 3],
    pulse_group: bool,
    pulse_hsv: bool,
    delay: f32,
    spawned: bool,
    multi: bool,
}

/// Value of a colour channel.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Paint {
    rgb: [f32; 3],
    opacity: f32,
    blending: bool,
    copies: u32,
    hsv: Hsv,
    player: u8,
}

impl Default for Paint {
    fn default() -> Self {
        Self {
            rgb: [1.0; 3],
            opacity: 1.0,
            blending: false,
            copies: 0,
            hsv: Hsv::default(),
            player: 0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Fade {
    channel: usize,
    from: [f32; 4],
    trigger: u32,
    time: f32,
}

#[derive(Debug, Clone, Copy)]
struct Effect {
    trigger: u32,
    time: f32,
    done: f32,
    /// Opacity at the start, for alpha triggers.
    from: f32,
}

/// Colour that temporarily covers an object: rgb and strength.
pub type Glow = [f32; 4];

#[derive(Debug, Clone)]
struct Group {
    members: Vec<u32>,
    on: bool,
    opacity: f32,
}

struct Fixed {
    bodies: Vec<Body>,
    triggers: Vec<Trigger>,
    /// Numbers of the triggers that start when the player passes them.
    timeline: Vec<u32>,
    by_group: HashMap<u16, Vec<u32>>,
    bins: Vec<Vec<u32>>,
    moving: Vec<u32>,
    end: f32,
}

/// How far from its middle an object can be touched by the middle of a player.
fn reach(body: &Body) -> f32 {
    body.half.0.hypot(body.half.1) + 20.0
}

/// Everything in the level except the player.
#[derive(Clone)]
pub struct Env {
    fixed: Arc<Fixed>,
    poses: Vec<Pose>,
    groups: HashMap<u16, Group>,
    next: usize,
    effects: Vec<Effect>,
    waiting: Vec<(f32, u32)>,
    fades: Vec<Fade>,
    pulses: Vec<Effect>,
    paints: Vec<Paint>,
    used: BTreeSet<u32>,
    /// Collected coins and broken bricks.
    hidden: BTreeSet<u32>,
    pub shake: f32,
    shake_time: f32,
}

impl Env {
    pub fn new(level: &Level) -> Self {
        let mut bodies: Vec<Body> = level.objects.iter().map(Body::new).collect();
        let mut triggers = Vec::new();
        for (i, o) in level.objects.iter().enumerate() {
            if let Some(trigger) = Trigger::new(o, i as u32) {
                triggers.push(trigger);
            }
        }

        let targets: BTreeSet<u16> = triggers.iter().filter_map(Trigger::changes_group).collect();
        let mut groups: HashMap<u16, Group> = HashMap::new();
        let mut poses = Vec::new();
        for (i, body) in bodies.iter_mut().enumerate() {
            for &g in &body.groups {
                let new = Group { members: Vec::new(), on: true, opacity: 1.0 };
                groups.entry(g).or_insert(new).members.push(i as u32);
            }
            if body.groups.iter().any(|g| targets.contains(g)) {
                body.pose = poses.len() as u32;
                poses.push(body.start);
            }
        }

        let last = bodies.iter().map(|b| b.start.x).fold(0.0, f32::max).min(1e7);
        let mut bins = vec![Vec::new(); (last / BIN) as usize + 2];
        let mut moving = Vec::new();
        for (i, b) in bodies.iter().enumerate().filter(|(_, b)| b.touchable) {
            if b.pose != NO_POSE {
                moving.push(i as u32);
                continue;
            }
            // Bins are looked up by the middle of the player, so add its size.
            let reach = reach(b);
            let first = ((b.start.x - reach) / BIN).max(0.0) as usize;
            let end = ((b.start.x + reach) / BIN).max(0.0) as usize;
            for bin in bins.iter_mut().take(end + 1).skip(first) {
                bin.push(i as u32);
            }
        }

        let mut timeline: Vec<u32> = Vec::new();
        let mut by_group: HashMap<u16, Vec<u32>> = HashMap::new();
        for (i, t) in triggers.iter().enumerate() {
            if t.spawned {
                for &g in &t.groups {
                    by_group.entry(g).or_default().push(i as u32);
                }
            } else if !bodies[t.body as usize].touchable {
                timeline.push(i as u32);
            }
        }
        timeline.sort_by(|a, b| triggers[*a as usize].x.total_cmp(&triggers[*b as usize].x));

        let mut paints = vec![Paint::default(); CHANNELS];
        paints[1000].rgb = [0.16, 0.24, 0.47];
        paints[1001].rgb = [0.1, 0.16, 0.35];
        for (&id, c) in &level.colors {
            if let Some(paint) = paints.get_mut(id as usize) {
                *paint = Paint {
                    rgb: c.rgb.map(|v| f32::from(v) / 255.0),
                    opacity: c.opacity,
                    blending: c.blending,
                    copies: c.copies.unwrap_or(0),
                    hsv: c.hsv,
                    player: c.player,
                };
            }
        }

        let fixed = Fixed { bodies, triggers, timeline, by_group, bins, moving, end: last + 300.0 };
        Self {
            fixed: Arc::new(fixed),
            poses,
            groups,
            next: 0,
            effects: Vec::new(),
            waiting: Vec::new(),
            fades: Vec::new(),
            pulses: Vec::new(),
            paints,
            used: BTreeSet::new(),
            hidden: BTreeSet::new(),
            shake: 0.0,
            shake_time: 0.0,
        }
    }

    /// Where the level is finished.
    pub fn end(&self) -> f32 {
        self.fixed.end
    }

    pub fn body(&self, i: u32) -> &Body {
        &self.fixed.bodies[i as usize]
    }

    pub fn pose(&self, i: u32) -> Pose {
        let body = self.body(i);
        if body.pose == NO_POSE { body.start } else { self.poses[body.pose as usize] }
    }

    /// Portals for size and mode as pairs of position and object number.
    pub(crate) fn gates(&self) -> Vec<(f32, u32)> {
        let is_gate =
            |b: &&Body| matches!(b.id, 12 | 13 | 47 | 99 | 101 | 111 | 660 | 745 | 1331 | 1933);
        let gates = self.fixed.bodies.iter().filter(is_gate);
        let mut gates: Vec<_> = gates.map(|b| (b.start.x, b.id)).collect();
        gates.sort_by(|a, b| a.0.total_cmp(&b.0));
        gates
    }

    /// Objects that can move, fade or vanish.
    pub fn changing(&self) -> impl Iterator<Item = u32> + '_ {
        let bodies = self.fixed.bodies.iter().enumerate();
        bodies
            .filter(|(_, b)| b.pose != NO_POSE || b.id == 142 || b.class == Some(Class::Brick))
            .map(|(i, _)| i as u32)
    }

    pub fn enabled(&self, i: u32) -> bool {
        self.body(i).groups.iter().all(|g| self.groups[g].on)
    }

    /// Removes an object for the rest of the attempt.
    pub(crate) fn hide(&mut self, i: u32) {
        self.hidden.insert(i);
    }

    /// Opacity from the groups of an object, 0 if it is switched off.
    pub fn opacity(&self, i: u32) -> f32 {
        if self.hidden.contains(&i) {
            return 0.0;
        }
        let groups = self.body(i).groups.iter().map(|g| &self.groups[g]);
        groups.fold(1.0, |all, g| if g.on { all * g.opacity } else { 0.0 })
    }

    /// Calls `f` for every object near `x` that can be touched.
    pub(crate) fn near(&self, x: f32, mut f: impl FnMut(u32, &Body, Pose)) {
        if let Some(bin) = self.fixed.bins.get((x.max(0.0) / BIN) as usize) {
            for &i in bin {
                f(i, self.body(i), self.body(i).start);
            }
        }
        for &i in &self.fixed.moving {
            let (body, pose) = (self.body(i), self.pose(i));
            if (pose.x - x).abs() < 40.0 + body.half.0 + body.half.1 && self.enabled(i) {
                f(i, body, pose);
            }
        }
    }

    /// Calls `f` once for every object between two positions that can be touched.
    pub(crate) fn window(&self, from: f32, to: f32, mut f: impl FnMut(&Body, Pose)) {
        let bin = |x: f32| (x.max(0.0) / BIN) as usize;
        let (first, last) = (bin(from), bin(to));
        for number in first..=last.min(self.fixed.bins.len().saturating_sub(1)) {
            for &i in &self.fixed.bins[number] {
                let body = self.body(i);
                // Wide objects are in several bins.
                let start = bin(body.start.x - reach(body)).max(first);
                if start == number && !self.hidden.contains(&i) {
                    f(body, body.start);
                }
            }
        }
        for &i in &self.fixed.moving {
            let (body, pose) = (self.body(i), self.pose(i));
            let far = reach(body);
            if pose.x + far > from && pose.x - far < to && self.enabled(i) {
                f(body, pose);
            }
        }
    }

    /// Starts everything the player at `x` has reached and advances effects.
    pub fn step(&mut self, x: f32, dx: f32) {
        let fixed = self.fixed.clone();
        while let Some(&t) = fixed.timeline.get(self.next) {
            let trigger = &fixed.triggers[t as usize];
            if trigger.x > x {
                break;
            }
            self.next += 1;
            if trigger.groups.iter().all(|g| self.groups[g].on) {
                self.start(t);
            }
        }
        let mut due = Vec::new();
        self.waiting.retain_mut(|(time, group)| {
            *time -= crate::DT;
            if *time <= 0.0 {
                due.push(*group as u16);
            }
            *time > 0.0
        });
        for group in due {
            self.spawn(group);
        }

        let mut effects = std::mem::take(&mut self.effects);
        effects.retain_mut(|e| self.advance(e, &fixed.triggers[e.trigger as usize], dx));
        effects.append(&mut self.effects);
        self.effects = effects;

        let paints = &mut self.paints;
        self.fades.retain_mut(|f| {
            let t = &fixed.triggers[f.trigger as usize];
            f.time += crate::DT;
            let p = if t.duration > 0.0 { (f.time / t.duration).min(1.0) } else { 1.0 };
            let paint = &mut paints[f.channel];
            for (i, value) in paint.rgb.iter_mut().enumerate() {
                *value = f.from[i] + (t.color.rgb[i] - f.from[i]) * p;
            }
            paint.opacity = f.from[3] + (t.color.opacity - f.from[3]) * p;
            p < 1.0
        });
        self.pulses.retain_mut(|p| {
            p.time += crate::DT;
            p.time < fixed.triggers[p.trigger as usize].times.iter().sum()
        });
        self.shake_time -= crate::DT;
        if self.shake_time <= 0.0 {
            self.shake = 0.0;
        }
    }

    fn spawn(&mut self, group: u16) {
        let fixed = self.fixed.clone();
        if self.groups.get(&group).is_some_and(|g| !g.on) {
            return;
        }
        for &t in fixed.by_group.get(&group).into_iter().flatten() {
            if fixed.triggers[t as usize].groups.iter().all(|g| self.groups[g].on) {
                self.start(t);
            }
        }
    }

    /// Starts the trigger that belongs to a touched object.
    pub(crate) fn fire(&mut self, body: usize) {
        let i = self.fixed.triggers.binary_search_by_key(&(body as u32), |t| t.body);
        if let Ok(i) = i
            && (self.fixed.triggers[i].multi || self.used.insert(body as u32))
        {
            self.start(i as u32);
        }
    }

    fn start(&mut self, number: u32) {
        let fixed = self.fixed.clone();
        let t = &fixed.triggers[number as usize];
        let effect = Effect { trigger: number, time: 0.0, done: 0.0, from: 0.0 };
        match t.kind {
            COLOR => {
                let ground = t.tint_ground.then_some(1001);
                for channel in std::iter::once(t.channel).chain(ground) {
                    self.fades.retain(|f| f.channel != channel);
                    let paint = &mut self.paints[channel];
                    let from = [paint.rgb[0], paint.rgb[1], paint.rgb[2], paint.opacity];
                    *paint = Paint { rgb: paint.rgb, opacity: paint.opacity, ..t.color };
                    self.fades.push(Fade { channel, from, trigger: number, time: 0.0 });
                }
            }
            MOVE | ROTATE | FOLLOW => self.effects.push(effect),
            ALPHA => {
                if let Some(g) = self.groups.get(&t.target) {
                    let kind = |e: &Effect| &fixed.triggers[e.trigger as usize];
                    self.effects.retain(|e| kind(e).kind != ALPHA || kind(e).target != t.target);
                    self.effects.push(Effect { from: g.opacity, ..effect });
                }
            }
            TOGGLE => {
                if let Some(g) = self.groups.get_mut(&t.target) {
                    g.on = t.activate;
                }
            }
            SPAWN => self.waiting.push((t.delay, u32::from(t.target))),
            PULSE => self.pulses.push(effect),
            STOP => {
                let hit = |i: u32| fixed.triggers[i as usize].groups.contains(&t.target);
                self.effects.retain(|e| !hit(e.trigger));
                self.pulses.retain(|e| !hit(e.trigger));
                self.waiting.retain(|(_, g)| *g != u32::from(t.target));
            }
            SHAKE => (self.shake, self.shake_time) = (t.amount, t.duration),
            _ => {}
        }
    }

    fn center(&self, group: u16) -> Option<(f32, f32)> {
        let members = &self.groups.get(&group)?.members;
        let mut low = (f32::MAX, f32::MAX);
        let mut high = (f32::MIN, f32::MIN);
        for p in members.iter().map(|&i| self.pose(i)) {
            low = (low.0.min(p.x), low.1.min(p.y));
            high = (high.0.max(p.x), high.1.max(p.y));
        }
        Some(((low.0 + high.0) / 2.0, (low.1 + high.1) / 2.0))
    }

    /// Advances one effect and says whether it goes on.
    fn advance(&mut self, e: &mut Effect, t: &Trigger, dx: f32) -> bool {
        let first = e.time == 0.0;
        e.time += crate::DT;
        let linear = if t.duration > 0.0 { (e.time / t.duration).min(1.0) } else { 1.0 };
        let eased = ease(t.easing, linear, t.rate);
        let step = eased - e.done;
        e.done = eased;
        match t.kind {
            MOVE => {
                let mut by = (t.move_by.0 * step, t.move_by.1 * step);
                if t.to_target
                    && let (Some(from), Some(to)) = (self.center(t.target), self.center(t.other))
                {
                    // Cover the remaining way in the remaining time.
                    let part = if linear >= 1.0 { 1.0 } else { step / (1.0 - eased + step) };
                    by = ((to.0 - from.0) * part, (to.1 - from.1) * part);
                    match t.axis {
                        1 => by.1 = 0.0,
                        2 => by.0 = 0.0,
                        _ => {}
                    }
                }
                if t.lock.0 {
                    by.0 += dx;
                }
                self.transform(t.target, |p| {
                    p.x += by.0;
                    p.y += by.1;
                });
            }
            ROTATE => {
                let angle = t.degrees * step;
                let center = self.center(if t.other != 0 { t.other } else { t.target });
                if let Some((cx, cy)) = center {
                    let (sin, cos) = (-angle).to_radians().sin_cos();
                    self.transform(t.target, |p| {
                        if t.other != 0 {
                            let (x, y) = (p.x - cx, p.y - cy);
                            (p.x, p.y) = (cx + x * cos - y * sin, cy + x * sin + y * cos);
                        }
                        if !t.lock_rotation {
                            p.rotation += angle;
                        }
                    });
                }
            }
            FOLLOW => {
                if let Some(now) = self.center(t.other) {
                    // `done` and `from` hold the last position of the leader.
                    let last = if first { now } else { (e.from, e.amount_y()) };
                    let by = ((now.0 - last.0) * t.move_by.0, (now.1 - last.1) * t.move_by.1);
                    self.transform(t.target, |p| {
                        p.x += by.0;
                        p.y += by.1;
                    });
                    (e.from, e.done) = now;
                }
            }
            ALPHA => {
                if let Some(g) = self.groups.get_mut(&t.target) {
                    g.opacity = e.from + (t.amount - e.from) * linear;
                }
            }
            _ => return false,
        }
        linear < 1.0
    }

    fn transform(&mut self, group: u16, f: impl Fn(&mut Pose)) {
        let Some(group) = self.groups.get(&group) else { return };
        for &i in &group.members {
            let pose = self.fixed.bodies[i as usize].pose;
            if pose != NO_POSE {
                f(&mut self.poses[pose as usize]);
            }
        }
    }

    /// Current colours of all channels as red, green, blue, opacity, and
    /// whether they are added to the background.
    pub fn colors(&self) -> Vec<([f32; 4], bool)> {
        let mut out: Vec<_> = (0..CHANNELS)
            .map(|i| {
                let (rgb, opacity) = self.color(i, 0);
                ([rgb[0], rgb[1], rgb[2], opacity], self.paints[i].blending)
            })
            .collect();
        let bg = self.color(1000, 0).0;
        let light = Hsv { h: 0.0, s: -0.2, v: 0.2, add_s: true, add_v: true }.apply(bg);
        let set = |rgb: [f32; 3], blend| ([rgb[0], rgb[1], rgb[2], 1.0], blend);
        out[1005] = set(PLAYER_COLORS[0], out[1005].1);
        out[1006] = set(PLAYER_COLORS[1], out[1006].1);
        out[1007] = set(light, true);
        out[1010] = set([0.0; 3], false);
        out[1011] = set([1.0; 3], false);
        for p in &self.pulses {
            let t = &self.fixed.triggers[p.trigger as usize];
            if !t.pulse_group && (t.target as usize) < CHANNELS {
                let out = &mut out[t.target as usize].0;
                let glow = self.pulse(p, t, [out[0], out[1], out[2]]);
                mix(out, glow);
            }
        }
        out
    }

    fn color(&self, i: usize, depth: u32) -> ([f32; 3], f32) {
        let p = &self.paints[i];
        let copied = p.copies as usize;
        let rgb = match p.player {
            1 | 2 => PLAYER_COLORS[usize::from(p.player) - 1],
            _ if copied > 0 && copied < CHANNELS && depth < 8 => {
                p.hsv.apply(self.color(copied, depth + 1).0)
            }
            _ => p.rgb,
        };
        (rgb, p.opacity)
    }

    fn pulse(&self, p: &Effect, t: &Trigger, base: [f32; 3]) -> Glow {
        let [fade_in, hold, fade_out] = t.times;
        let strength = if p.time < fade_in {
            p.time / fade_in
        } else if p.time < fade_in + hold || fade_out <= 0.0 {
            1.0
        } else {
            1.0 - ((p.time - fade_in - hold) / fade_out).min(1.0)
        };
        let copied = t.color.copies as usize;
        let rgb = if !t.pulse_hsv {
            t.color.rgb
        } else if copied > 0 && copied < CHANNELS {
            t.color.hsv.apply(self.color(copied, 0).0)
        } else {
            t.color.hsv.apply(base)
        };
        [rgb[0], rgb[1], rgb[2], strength]
    }

    /// Colour laid over an object by pulse triggers.
    pub fn glow(&self, i: u32) -> Glow {
        let mut out = [0.0; 4];
        for p in &self.pulses {
            let t = &self.fixed.triggers[p.trigger as usize];
            if t.pulse_group && self.body(i).groups.contains(&t.target) {
                let new = self.pulse(p, t, [1.0; 3]);
                if new[3] >= out[3] {
                    out = new;
                }
            }
        }
        out
    }
}

fn mix(out: &mut [f32; 4], glow: Glow) {
    for i in 0..3 {
        out[i] += (glow[i] - out[i]) * glow[3];
    }
}

impl Effect {
    fn amount_y(&self) -> f32 {
        self.done
    }
}

impl Body {
    fn new(o: &Object) -> Self {
        let kind = object_type(o.id);
        let class = kind.map(|k| k.class);
        let (w, h) = match o.id {
            // Orbs, pads and portals react in a fixed area.
            36 | 84 | 141 | 1022 | 1330 | 1333 | 1704 | 1751 => (36.0, 36.0),
            35 | 67 | 140 | 1332 => (25.0, 5.0),
            10..=13 | 45..=47 | 99 | 101 | 111 | 286 | 287 | 660 | 745 | 1331 | 747 | 1933 => {
                (30.0, 80.0)
            }
            200..=203 | 1334 => (35.0, 50.0),
            142 => (36.0, 36.0),
            1595 => (30.0, 30.0),
            _ => match kind {
                Some(k) => match k.class {
                    // Only the middle of a spike is deadly.
                    Class::Hazard => (k.width * 0.2, k.height * 0.4),
                    Class::Saw => (k.width * 0.74, k.width * 0.74),
                    _ => (k.width, k.height),
                },
                None => (30.0, 30.0),
            },
        };
        let scale = (
            o.scale_x * if o.flip_x { -1.0 } else { 1.0 },
            o.scale_y * if o.flip_y { -1.0 } else { 1.0 },
        );
        let touch_trigger = o.flag(11) && class == Some(Class::Trigger);
        let touchable = !o.flag(121)
            && (touch_trigger
                || matches!(
                    class,
                    Some(Class::Solid | Class::Slope | Class::Hazard | Class::Saw | Class::Brick)
                )
                || crate::player::action(o.id).is_some());
        Self {
            id: o.id,
            class,
            half: (w / 2.0 * o.scale_x.abs(), h / 2.0 * o.scale_y.abs()),
            scale,
            start: Pose { x: o.x, y: o.y, rotation: o.rotation },
            groups: o.groups.iter().filter_map(|g| u16::try_from(*g).ok()).collect(),
            value: o.number(54),
            touchable,
            pose: NO_POSE,
        }
    }
}

const COLOR: u32 = 899;
const MOVE: u32 = 901;
const PULSE: u32 = 1006;
const ALPHA: u32 = 1007;
const TOGGLE: u32 = 1049;
const SPAWN: u32 = 1268;
const ROTATE: u32 = 1346;
const FOLLOW: u32 = 1347;
const SHAKE: u32 = 1520;
const STOP: u32 = 1616;

impl Trigger {
    fn new(o: &Object, body: u32) -> Option<Self> {
        let group = |key| o.number(key) as u16;
        let (kind, channel) = match o.id {
            29 => (COLOR, 1000),
            30 => (COLOR, 1001),
            104 | 915 => (COLOR, 1002),
            105 => (COLOR, 1004),
            221 => (COLOR, 1),
            717 => (COLOR, 2),
            718 => (COLOR, 3),
            743 => (COLOR, 4),
            744 => (COLOR, 1003),
            899 => (COLOR, o.number(23).max(1.0) as usize),
            MOVE | PULSE | ALPHA | TOGGLE | SPAWN | ROTATE | FOLLOW | SHAKE | STOP => (o.id, 0),
            _ => return None,
        };
        if channel >= CHANNELS {
            return None;
        }
        let rgb = [7, 8, 9].map(|k| (o.number(k) / 255.0).clamp(0.0, 1.0));
        let turns = o.number(68) + 360.0 * o.number(69);
        let follow = kind == FOLLOW;
        let hsv = o.property(49).and_then(Hsv::parse).unwrap_or_default();
        Some(Self {
            x: o.x,
            body,
            kind,
            groups: o.groups.iter().filter_map(|g| u16::try_from(*g).ok()).collect(),
            target: group(51),
            other: group(71),
            duration: o.number(10).max(0.0),
            easing: o.number(30) as u32,
            rate: if o.property(85).is_some() { o.number(85) } else { 2.0 },
            move_by: if follow {
                (o.number(72), o.number(73))
            } else {
                // Ten steps of the trigger are one block.
                (o.number(28) * 3.0, o.number(29) * 3.0)
            },
            lock: (o.flag(58), o.flag(59)),
            to_target: o.flag(100),
            axis: o.number(101) as u8,
            degrees: turns,
            lock_rotation: o.flag(70),
            amount: if kind == SHAKE { o.number(75) } else { o.number(35) },
            activate: o.flag(56),
            channel,
            tint_ground: o.id == 29 && o.flag(14),
            color: Paint {
                rgb,
                opacity: if o.property(35).is_some() { o.number(35) } else { 1.0 },
                blending: o.flag(17),
                copies: o.number(50) as u32,
                hsv,
                player: if o.flag(15) { 1 } else { 2 * u8::from(o.flag(16)) },
            },
            times: [45, 46, 47].map(|k| o.number(k).max(0.0)),
            pulse_group: o.flag(52),
            pulse_hsv: o.flag(48),
            delay: o.number(63).max(0.0),
            spawned: o.flag(62),
            multi: o.flag(87) || o.flag(104),
        })
    }

    /// The group whose objects this trigger changes.
    fn changes_group(&self) -> Option<u16> {
        match self.kind {
            MOVE | ALPHA | TOGGLE | ROTATE | FOLLOW => Some(self.target),
            PULSE if self.pulse_group => Some(self.target),
            _ => None,
        }
    }
}

/// Usual easing curves. `t` runs from 0 to 1.
fn ease(kind: u32, t: f32, rate: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    if t <= 0.0 || t >= 1.0 {
        return t.clamp(0.0, 1.0);
    }
    let rate = if rate > 0.0 { rate } else { 2.0 };
    fn bounce(t: f32) -> f32 {
        let part = |t: f32, base: f32| 7.5625 * t * t + base;
        match t {
            t if t < 1.0 / 2.75 => part(t, 0.0),
            t if t < 2.0 / 2.75 => part(t - 1.5 / 2.75, 0.75),
            t if t < 2.5 / 2.75 => part(t - 2.25 / 2.75, 0.9375),
            t => part(t - 2.625 / 2.75, 0.984_375),
        }
    }
    let ease_in = |family: u32, t: f32| match family {
        0 => t.powf(rate),
        1 => -(2.0f32.powf(10.0 * (t - 1.0))) * ((t - 1.0 - 0.075) * TAU / 0.3).sin(),
        2 => 1.0 - bounce(1.0 - t),
        3 => 2.0f32.powf(10.0 * (t - 1.0)),
        4 => 1.0 - (t * PI / 2.0).cos(),
        _ => t * t * (2.70158 * t - 1.70158),
    };
    if kind == 0 || kind > 18 {
        return t;
    }
    let family = (kind - 1) / 3;
    match (kind - 1) % 3 {
        0 if t < 0.5 => ease_in(family, t * 2.0) / 2.0,
        0 => 1.0 - ease_in(family, 2.0 - t * 2.0) / 2.0,
        1 => ease_in(family, t),
        _ => 1.0 - ease_in(family, 1.0 - t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(level: &str, seconds: f32) -> Env {
        let mut env = Env::new(&Level::parse(level));
        for i in 0..(seconds / crate::DT).round() as u32 {
            env.step(i as f32, 1.0);
        }
        env
    }

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for kind in 0..=18 {
            for t in [0.0, 0.001, 0.999, 1.0] {
                assert!((ease(kind, t, 2.0) - t.round()).abs() < 0.02, "curve {kind} at {t}");
            }
        }
    }

    #[test]
    fn moves_groups_and_rotates_them_around_others() {
        let env = run(";1,1,2,300,3,15,57,1;1,901,2,0,3,0,51,1,28,10,29,-5,10,0.5,30,1;", 1.0);
        let pose = env.pose(0);
        assert!((pose.x - 330.0).abs() < 0.01 && pose.y.abs() < 0.01, "{pose:?}");

        // A quarter turn clockwise takes the right side to the bottom.
        let env = run(
            ";1,1,2,130,3,100,57,1;1,1,2,100,3,100,57,2;1,1346,2,0,3,0,51,1,71,2,68,90,10,0.5;",
            1.0,
        );
        let pose = env.pose(0);
        assert!((pose.x - 100.0).abs() < 0.1 && (pose.y - 70.0).abs() < 0.1, "{pose:?}");
        assert!((pose.rotation - 90.0).abs() < 0.01);
    }

    #[test]
    fn toggles_spawns_fades_and_colors() {
        let env = run(
            ";1,1,2,300,3,15,57,1;1,1049,2,0,3,0,51,1,57,2,62,1;1,1268,2,0,3,0,51,2,63,0.2;\
             1,1,2,300,3,15,57,3;1,1007,2,0,3,0,51,3,35,0.5,10,0.1;1,29,2,0,3,0,7,255,10,0.1;",
            0.5,
        );
        assert!(!env.enabled(0));
        assert_eq!((env.opacity(0), env.opacity(3)), (0.0, 0.5));
        assert_eq!(env.colors()[1000].0, [1.0, 0.0, 0.0, 1.0]);
    }
}
