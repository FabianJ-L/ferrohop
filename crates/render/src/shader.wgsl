struct Camera {
    center: vec2f,
    half_size: vec2f,
    floor: f32,
    ceiling: f32,
    time: f32,
    fade: f32,
}

struct Sprite {
    origin: vec2f,
    offset: vec2f,
    axis_x: vec2f,
    axis_y: vec2f,
    uv: vec2u,
    // Colour slot in the low half, then layer (4 bits) and turning speed (2 bits).
    look: u32,
    unused: u32,
}

struct Color {
    rgba: vec4f,
    additive: vec4f,
}

// Where a moving object is right now. Number 0 is for all others.
struct State {
    position: vec2f,
    turn: vec2f,
    opacity: vec4f,
    glow: vec4f,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> sprites: array<Sprite>;
@group(0) @binding(2) var<storage, read> colors: array<Color>;
@group(0) @binding(3) var<storage, read> states: array<State>;
@group(0) @binding(4) var atlas: texture_2d_array<f32>;
@group(0) @binding(5) var background: texture_2d<f32>;
@group(0) @binding(6) var ground: texture_2d<f32>;
@group(0) @binding(7) var smooth_sampler: sampler;
@group(0) @binding(8) var tile_sampler: sampler;

struct Vertex {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) color: vec4f,
    @location(2) @interpolate(flat) additive: f32,
    @location(3) @interpolate(flat) layer: u32,
}

fn corner(i: u32) -> vec2f {
    return vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
}

fn to_clip(world: vec2f) -> vec4f {
    return vec4f((world - camera.center) / camera.half_size, 0.0, 1.0);
}

fn turned(p: vec2f, turn: vec2f) -> vec2f {
    return vec2f(p.x * turn.x + p.y * turn.y, p.y * turn.x - p.x * turn.y);
}

@vertex
fn level_vertex(@builtin(vertex_index) i: u32, @location(0) number: vec2u) -> Vertex {
    let s = sprites[number.x];
    let c = corner(i);
    let speed = f32((s.look >> 20u) & 3u);
    // Speed 2 is not a turn but a pulse.
    let size = select(1.0, 0.3 + 0.3 * abs(cos(camera.time * 3.7)), speed == 2.0);
    var local = s.offset + (s.axis_x * c.x + s.axis_y * c.y) * size;
    if speed > 0.0 {
        let angle = (speed - 2.0) * 3.5 * camera.time;
        local = turned(local, vec2f(cos(angle), sin(angle)));
    }
    let slot = colors[s.look & 0xffffu];
    var color = slot.rgba;
    var origin = s.origin;
    if number.y > 0u {
        let state = states[number.y];
        origin = state.position;
        local = turned(local, state.turn);
        color = vec4f(mix(color.rgb, state.glow.rgb, state.glow.a), color.a * state.opacity.x);
    }
    // Objects appear and vanish softly at the edges of the screen.
    let edge = abs(camera.half_size.x) - abs(origin.x - camera.center.x);
    let reach = length(s.axis_x) + length(s.axis_y);
    if camera.fade > 0.0 && reach < 60.0 {
        color.a *= clamp((edge + 15.0) / camera.fade, 0.0, 1.0);
    }

    let low = unpack2x16unorm(s.uv.x);
    let high = unpack2x16unorm(s.uv.y);
    var out: Vertex;
    out.clip = to_clip(origin + local);
    out.uv = mix(low, high, vec2f(c.x, -c.y) * 0.5 + 0.5);
    out.color = color;
    out.additive = slot.additive.x;
    out.layer = (s.look >> 16u) & 15u;
    return out;
}

@vertex
fn single_vertex(
    @builtin(vertex_index) i: u32,
    @location(0) position: vec2f,
    @location(1) axis_x: vec2f,
    @location(2) axis_y: vec2f,
    @location(3) uv: vec4f,
    @location(4) color: vec4f,
    @location(5) additive: f32,
    @location(6) layer: u32,
) -> Vertex {
    let c = corner(i);
    var out: Vertex;
    out.clip = to_clip(position + axis_x * c.x + axis_y * c.y);
    out.uv = mix(uv.xy, uv.zw, vec2f(c.x, -c.y) * 0.5 + 0.5);
    out.color = color;
    out.additive = additive;
    out.layer = layer;
    return out;
}

@fragment
fn sprite_fragment(in: Vertex) -> @location(0) vec4f {
    let texel = textureSample(atlas, smooth_sampler, in.uv, in.layer);
    let alpha = texel.a * in.color.a;
    // Premultiplied. Without alpha the colour is added to what is behind it.
    return vec4f(texel.rgb * in.color.rgb * in.color.a, alpha * (1.0 - in.additive));
}

struct Area {
    @builtin(position) clip: vec4f,
    @location(0) world: vec2f,
}

@vertex
fn area_vertex(@builtin(vertex_index) i: u32) -> Area {
    var out: Area;
    out.clip = vec4f(corner(i), 0.0, 1.0);
    out.world = camera.center + corner(i) * camera.half_size;
    return out;
}

@fragment
fn background_fragment(in: Area) -> @location(0) vec4f {
    // Far away: moves at a tenth of the speed.
    let x = in.world.x - camera.center.x * 0.9;
    // Only sideways does the picture repeat. Upwards it stops at its end, so
    // that its dark top never shows up below its bright bottom.
    let half = abs(camera.half_size.y);
    let rise = clamp(camera.center.y * 0.1, 0.0, max(512.0 - 2.0 * half, 0.0));
    let height = in.world.y - camera.center.y + half + rise;
    let uv = vec2f(x / 512.0, clamp(1.0 - height / 512.0, 0.002, 0.998));
    let texel = textureSample(background, tile_sampler, uv);
    return vec4f(texel.rgb * colors[1000].rgba.rgb, 1.0);
}

@fragment
fn ground_fragment(in: Area) -> @location(0) vec4f {
    let below = camera.floor - in.world.y;
    let above = in.world.y - camera.ceiling;
    let depth = max(below, above);
    let texel = textureSample(ground, tile_sampler, vec2f(in.world.x, clamp(depth, 0.5, 127.5)) / 128.0);
    let middle = 1.0 - abs(in.world.x - camera.center.x) / abs(camera.half_size.x);
    let line = clamp(1.5 - abs(depth), 0.0, 1.0) * clamp(middle * 2.0, 0.0, 1.0);
    let base = texel.rgb * colors[1001].rgba.rgb;
    if depth < 0.0 {
        return vec4f(colors[1002].rgba.rgb * line, line);
    }
    return vec4f(mix(base, colors[1002].rgba.rgb, line), 1.0);
}
