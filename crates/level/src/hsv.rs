use crate::model::finite;

/// Colour shift: hue in degrees, saturation and brightness as factors, or
/// added to the colour if the flag is set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsv {
    pub h: f32,
    pub s: f32,
    pub v: f32,
    pub add_s: bool,
    pub add_v: bool,
}

impl Default for Hsv {
    fn default() -> Self {
        Self { h: 0.0, s: 1.0, v: 1.0, add_s: false, add_v: false }
    }
}

impl Hsv {
    /// Parses `{h}a{s}a{v}a{add_s}a{add_v}`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('a');
        let mut number = || finite(parts.next()?);
        let (h, s, v) = (number()?, number()?, number()?);
        Some(Self { h, s, v, add_s: number()? != 0.0, add_v: number()? != 0.0 })
    }

    pub fn apply(&self, [r, g, b]: [f32; 3]) -> [f32; 3] {
        if *self == Self::default() {
            return [r, g, b];
        }
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        let hue = if d <= 0.0 {
            0.0
        } else if max == r {
            60.0 * ((g - b) / d)
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        let s = if max > 0.0 { d / max } else { 0.0 };
        let shift = |old: f32, by: f32, add: bool| {
            let new = if add { old + by } else { old * by };
            new.clamp(0.0, 1.0)
        };
        let h = (hue + self.h).rem_euclid(360.0) / 60.0;
        let s = shift(s, self.s, self.add_s);
        let v = shift(max, self.v, self.add_v);
        let channel = |n: f32| {
            let k = (n + h) % 6.0;
            v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        [channel(5.0), channel(3.0), channel(1.0)]
    }
}

/// Settings and colours before version 2.0 had a key for each channel.
pub(crate) const OLD_CHANNELS: [(&str, u32); 9] = [
    ("kS29", 1000),
    ("kS30", 1001),
    ("kS31", 1002),
    ("kS32", 1004),
    ("kS33", 1),
    ("kS34", 2),
    ("kS35", 3),
    ("kS36", 4),
    ("kS37", 1003),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts_colors() {
        let red = [1.0, 0.0, 0.0];
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(close(Hsv::parse("120a1a1a0a0").unwrap().apply(red), [0.0, 1.0, 0.0]));
        assert!(close(Hsv::parse("0a1a0.5a0a0").unwrap().apply(red), [0.5, 0.0, 0.0]));
        assert!(close(Hsv::parse("0a-1a0a1a1").unwrap().apply(red), [1.0, 1.0, 1.0]));
    }
}
