//! What is known about each object number: behaviour, size, layer, graphics.

use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Solid,
    Slope,
    Hazard,
    /// Round hazard.
    Saw,
    /// Breaks when the player runs into it.
    Brick,
    Deco,
    Trigger,
}

/// Which colour a graphic gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Drawn as it is.
    None,
    Black,
    /// Half see-through black.
    Shade,
    Main,
    Detail,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Name of the graphic without its ending, or "@" for a plain rectangle.
    pub frame: &'static str,
    pub role: Role,
    /// Drawn behind the player, whatever layer the object is on.
    pub behind: bool,
    pub dx: f32,
    pub dy: f32,
    pub rotation: f32,
    /// How often the graphic is mirrored to complete the picture, per axis.
    pub mirror: (bool, bool),
    /// Swaps left and right of the graphic before it is turned.
    pub flipped: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ObjectType {
    pub class: Class,
    pub width: f32,
    pub height: f32,
    pub dx: f32,
    pub dy: f32,
    pub z_layer: i32,
    pub z_order: i32,
    pub main: u32,
    pub detail: u32,
    pub parts: Vec<Part>,
}

/// Looks up an object number. Not every object is known yet.
pub fn object_type(id: u32) -> Option<&'static ObjectType> {
    types().get(&id)
}

pub fn all_object_types() -> impl Iterator<Item = &'static ObjectType> {
    types().values()
}

fn types() -> &'static HashMap<u32, ObjectType> {
    static TYPES: LazyLock<HashMap<u32, ObjectType>> = LazyLock::new(|| {
        include_str!("objects.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| parse(l).unwrap_or_else(|| panic!("bad line in objects.tsv: {l}")))
            .collect()
    });
    &TYPES
}

fn parse(line: &'static str) -> Option<(u32, ObjectType)> {
    let f: Vec<&'static str> = line.split('\t').collect();
    let number = |i: usize| f.get(i)?.parse::<f32>().ok();
    let object = ObjectType {
        class: match *f.get(1)? {
            "solid" => Class::Solid,
            "slope" => Class::Slope,
            "hazard" => Class::Hazard,
            "saw" => Class::Saw,
            "brick" => Class::Brick,
            "deco" => Class::Deco,
            "trigger" => Class::Trigger,
            _ => return None,
        },
        width: number(2)?,
        height: number(3)?,
        dx: number(4)?,
        dy: number(5)?,
        z_layer: f.get(6)?.parse().ok()?,
        z_order: f.get(7)?.parse().ok()?,
        main: f.get(8)?.parse().ok()?,
        detail: f.get(9)?.parse().ok()?,
        parts: f.get(10)?.split(' ').filter(|p| *p != "-").map(part).collect::<Option<_>>()?,
    };
    Some((f[0].parse().ok()?, object))
}

fn part(text: &'static str) -> Option<Part> {
    let f: Vec<&'static str> = text.split(':').collect();
    let [frame, role, dx, dy, rotation, mirror] = f[..] else { return None };
    Some(Part {
        frame,
        role: match role {
            "n" | "b" => Role::None,
            "k" => Role::Black,
            "s" => Role::Shade,
            "m" => Role::Main,
            "d" => Role::Detail,
            _ => return None,
        },
        behind: role == "b",
        dx: dx.parse().ok()?,
        dy: dy.parse().ok()?,
        rotation: rotation.parse().ok()?,
        mirror: match mirror {
            "w" | "f" => (false, false),
            "h" => (true, false),
            "q" => (true, true),
            _ => return None,
        },
        flipped: mirror == "f",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_readable() {
        let block = object_type(1).unwrap();
        assert_eq!((block.class, block.width, block.height), (Class::Solid, 30.0, 30.0));
        assert_eq!(object_type(8).unwrap().class, Class::Hazard);
        assert!(object_type(0).is_none());
    }
}
