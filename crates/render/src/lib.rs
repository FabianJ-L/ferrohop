//! Draws levels on the GPU.
//!
//! All sprites of a level stay on the GPU. The CPU only sends the numbers of
//! the visible ones, in drawing order, so a frame needs few draw calls.

mod assets;
mod builtin;
mod gpu;
mod scene;

pub use assets::{Assets, Frame};
pub use gpu::{Gpu, Offscreen, Renderer};
pub use scene::Scene;

use bytemuck::{Pod, Zeroable};
use ferrohop_game::Env;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// Visible height in level units (a block is 30).
pub const VIEW_HEIGHT: f32 = 320.0;

/// The point of the level in the middle of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
}

/// Everything about a picture that changes from frame to frame.
pub struct View<'a> {
    pub camera: Camera,
    pub env: Option<&'a Env>,
    /// Seconds, for things that always turn.
    pub time: f32,
    /// Height of the ground and of the ceiling.
    pub floor: f32,
    pub ceiling: f32,
    /// Shows the level from right to left.
    pub mirrored: bool,
    /// Drawn in the middle of the level, such as the player.
    pub middle: &'a [Sprite],
    /// Drawn on top of everything.
    pub front: &'a [Sprite],
}

impl View<'_> {
    pub fn new(camera: Camera) -> Self {
        Self {
            camera,
            env: None,
            time: 0.0,
            floor: 0.0,
            ceiling: f32::INFINITY,
            mirrored: false,
            middle: &[],
            front: &[],
        }
    }
}

/// Single graphic that is sent anew for each frame.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Sprite {
    position: [f32; 2],
    axis_x: [f32; 2],
    axis_y: [f32; 2],
    uv: [f32; 4],
    /// Premultiplied by the shader.
    color: [f32; 4],
    additive: f32,
    layer: u32,
}

impl Sprite {
    /// `scale` may be negative to mirror, `rotation` is clockwise in degrees.
    pub fn new(
        frame: &Frame,
        (x, y): (f32, f32),
        scale: (f32, f32),
        rotation: f32,
        color: [f32; 4],
    ) -> Self {
        let (sin, cos) = rotation.to_radians().sin_cos();
        let turn = |x: f32, y: f32| [cos * x + sin * y, -sin * x + cos * y];
        let [dx, dy] = turn(frame.offset.0 * scale.0, frame.offset.1 * scale.1);
        Self {
            position: [x + dx, y + dy],
            axis_x: turn(frame.size.0 / 2.0 * scale.0, 0.0),
            axis_y: turn(0.0, frame.size.1 / 2.0 * scale.1),
            uv: frame.uv,
            color,
            additive: 0.0,
            layer: frame.layer,
        }
    }

    /// Adds its colour to what is behind instead of covering it.
    pub fn glowing(mut self) -> Self {
        self.additive = 1.0;
        self
    }

    /// Mirrors the position and shape at a vertical line.
    pub fn mirror_at(&mut self, x: f32) {
        self.position[0] = 2.0 * x - self.position[0];
        self.axis_x[0] = -self.axis_x[0];
        self.axis_y[0] = -self.axis_y[0];
    }
}
