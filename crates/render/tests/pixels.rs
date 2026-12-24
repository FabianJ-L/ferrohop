//! Draws small levels on the real GPU and checks single pixels.

use std::sync::{LazyLock, Mutex, PoisonError};

use ferrohop_game::Env;
use ferrohop_level::Level;
use ferrohop_render::{Assets, Camera, Offscreen, Renderer, Scene, View};

const COLORS: &str =
    "kS38,1_0_2_0_3_0_6_1000|1_255_2_0_3_0_6_1|1_0_2_255_3_0_6_2|1_0_2_0_3_255_5_1_6_3";

const SIZE: u32 = 513;

/// Shared, because creating several Vulkan instances at once can crash drivers.
static SCREEN: LazyLock<Mutex<Offscreen>> =
    LazyLock::new(|| Mutex::new(Offscreen::new((SIZE, SIZE)).expect("these tests need a GPU")));

/// Colour in the middle of the screen, with the camera at (0, 100).
fn center(objects: &str) -> [u8; 3] {
    let screen = SCREEN.lock().unwrap_or_else(PoisonError::into_inner);
    let level = Level::parse(&format!("{COLORS};{objects}"));
    let assets = Assets::builtin();
    let mut renderer = Renderer::new(&screen.gpu, Offscreen::FORMAT, &assets).unwrap();
    renderer.load(&screen.gpu, &assets, Scene::new(&level, &assets)).unwrap();
    let env = Env::new(&level);
    let view = View { env: Some(&env), ..View::new(Camera { x: 0.0, y: 100.0 }) };
    screen.draw(&mut renderer, &view).unwrap();
    let pixels = screen.pixels().unwrap();
    let i = (SIZE / 2 * SIZE + SIZE / 2) as usize * 4;
    // Edges of shapes are soft, so nearly full brightness counts as full.
    [0, 1, 2].map(|c| if pixels[i + c] > 240 { 255 } else { pixels[i + c] })
}

#[test]
fn draws_objects_in_the_right_place_color_and_order() {
    assert_eq!(center(""), [0, 0, 0]);
    assert_eq!(center("1,1,2,0,3,100,21,1;"), [255, 0, 0]);
    assert_eq!(center("1,1,2,60,3,100,21,1;"), [0, 0, 0]);
    // The higher layer wins, not the later position in the file.
    assert_eq!(center("1,1,2,0,3,100,21,1,24,7;1,1,2,0,3,100,21,2,24,5;"), [255, 0, 0]);
    // Blending colours add up.
    assert_eq!(center("1,1,2,0,3,100,21,1,24,5;1,1,2,0,3,100,21,3,24,7;"), [255, 0, 255]);
}

#[test]
fn rotates_clockwise() {
    let spike = |y: i32, turn: i32| center(&format!("1,8,2,-10,3,{y},21,1,22,1,6,{turn};"));
    let (red, black) = ([255, 0, 0], [0, 0, 0]);
    // Right of the spike's middle: outside, unless it lies on its side.
    assert_eq!([0, 90, 180, 270].map(|turn| spike(100, turn)), [black, red, black, red]);
    // Upper right: next to the tip at 90 degrees, in the wide base at 270.
    assert_eq!([90, 270].map(|turn| spike(88, turn)), [black, red]);
}
