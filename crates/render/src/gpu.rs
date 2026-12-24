use bytemuck::{Pod, Zeroable};
use ferrohop_game::Env;
use ferrohop_level::Level;
use wgpu::util::DeviceExt;

use crate::assets::{Assets, Image};
use crate::scene::{GpuColor, GpuState, Item, Scene};
use crate::{Error, Sprite, VIEW_HEIGHT, View};

pub struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    /// Picks a GPU that can draw to `surface` if given: the one the screen is
    /// connected to if that is known, or else the fastest.
    pub fn new(instance: &wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<Self, Error> {
        let near = surface.and_then(|s| near_screen(instance, s));
        let adapter = match near {
            Some(adapter) => adapter,
            None => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: surface,
                ..Default::default()
            }))?,
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: adapter.limits(),
                ..Default::default()
            }))?;
        Ok(Self { adapter, device, queue })
    }

    pub fn name(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({})", info.name, info.backend)
    }
}

/// On laptops with two GPUs, each frame of the other one has to be copied
/// before it can be shown, which costs more time than drawing it.
fn near_screen(instance: &wgpu::Instance, surface: &wgpu::Surface) -> Option<wgpu::Adapter> {
    let mut connected = connected_gpus();
    connected.dedup();
    let &[(vendor, device)] = &connected[..] else { return None };
    let all = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::PRIMARY));
    all.into_iter().find(|a| {
        let info = a.get_info();
        (info.vendor, info.device) == (vendor, device) && a.is_surface_supported(surface)
    })
}

/// Vendor and device numbers of the GPUs with a screen, in order. Only Linux
/// tells; elsewhere this is empty.
fn connected_gpus() -> Vec<(u32, u32)> {
    let read = |path: std::path::PathBuf| std::fs::read_to_string(path).ok();
    let mut out = Vec::new();
    for connector in std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        let path = connector.path();
        if read(path.join("status")).is_none_or(|s| s.trim() != "connected") {
            continue;
        }
        let number = |name: &str| {
            let text = read(path.join("device/device").join(name))?;
            u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
        };
        out.extend(number("vendor").zip(number("device")));
    }
    out.sort_unstable();
    out
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuCamera {
    center: [f32; 2],
    half_size: [f32; 2],
    floor: f32,
    ceiling: f32,
    time: f32,
    fade: f32,
}

/// Distance from the edge of the screen where objects are fully visible.
const FADE: f32 = 60.0;

pub struct Renderer {
    bind_layout: wgpu::BindGroupLayout,
    atlas: wgpu::TextureView,
    samplers: [wgpu::Sampler; 2],
    camera: wgpu::Buffer,
    background: wgpu::RenderPipeline,
    ground: wgpu::RenderPipeline,
    level: wgpu::RenderPipeline,
    single: wgpu::RenderPipeline,
    items: wgpu::Buffer,
    middle: wgpu::Buffer,
    front: wgpu::Buffer,
    loaded: Loaded,
    env: Env,
}

/// What belongs to the current level.
struct Loaded {
    scene: Scene,
    bind_group: wgpu::BindGroup,
    sprites: wgpu::Buffer,
    tiles: [wgpu::TextureView; 2],
    color_buffer: wgpu::Buffer,
    colors: Vec<GpuColor>,
    state_buffer: wgpu::Buffer,
    states: Vec<GpuState>,
    section: Option<(i64, i64)>,
    resting: Vec<Item>,
    visible: Vec<Item>,
}

impl Renderer {
    /// Starts with an empty level.
    pub fn new(gpu: &Gpu, format: wgpu::TextureFormat, assets: &Assets) -> Result<Self, Error> {
        let device = &gpu.device;
        let atlas = texture(gpu, "atlas", &assets.layers, true);
        let sampler = |mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: mode,
                address_mode_v: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            })
        };
        let samplers = [wgpu::AddressMode::ClampToEdge, wgpu::AddressMode::Repeat].map(sampler);

        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty,
            count: None,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let storage = buffer(wgpu::BufferBindingType::Storage { read_only: true });
        let image = |view_dimension| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        };
        let sampling = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(0, buffer(wgpu::BufferBindingType::Uniform)),
                entry(1, storage),
                entry(2, storage),
                entry(3, storage),
                entry(4, image(wgpu::TextureViewDimension::D2Array)),
                entry(5, image(wgpu::TextureViewDimension::D2)),
                entry(6, image(wgpu::TextureViewDimension::D2)),
                entry(7, sampling),
                entry(8, sampling),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
        let pipeline = |vertex, fragment, buffers: &[Option<wgpu::VertexBufferLayout>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let instances = |array_stride, attributes| {
            Some(wgpu::VertexBufferLayout {
                array_stride,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes,
            })
        };
        const ITEM: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Uint32x2];
        const SPRITE: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x4, 4 => Float32x4,
            5 => Float32, 6 => Uint32
        ];
        let background = pipeline("area_vertex", "background_fragment", &[]);
        let ground = pipeline("area_vertex", "ground_fragment", &[]);
        let level = pipeline(
            "level_vertex",
            "sprite_fragment",
            &[instances(size_of::<Item>() as u64, &ITEM)],
        );
        let single = pipeline(
            "single_vertex",
            "sprite_fragment",
            &[instances(size_of::<Sprite>() as u64, &SPRITE)],
        );

        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera"),
            size: size_of::<GpuCamera>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let empty = Level::default();
        let scene = Scene::new(&empty, assets);
        let loaded = Loaded::new(gpu, assets, scene, &bind_layout, &atlas, &samplers, &camera)?;
        Ok(Self {
            bind_layout,
            atlas,
            samplers,
            camera,
            background,
            ground,
            level,
            single,
            items: buffer_for(device, wgpu::BufferUsages::VERTEX, 1 << 15),
            middle: buffer_for(device, wgpu::BufferUsages::VERTEX, 1 << 12),
            front: buffer_for(device, wgpu::BufferUsages::VERTEX, 1 << 14),
            loaded,
            env: Env::new(&empty),
        })
    }

    /// Replaces the level.
    pub fn load(&mut self, gpu: &Gpu, assets: &Assets, scene: Scene) -> Result<(), Error> {
        self.loaded = Loaded::new(
            gpu,
            assets,
            scene,
            &self.bind_layout,
            &self.atlas,
            &self.samplers,
            &self.camera,
        )?;
        Ok(())
    }

    /// Number of level sprites drawn in the last frame.
    pub fn visible_count(&self) -> usize {
        self.loaded.visible.len()
    }

    /// Draws one frame to `target`, which has the given size in pixels.
    pub fn draw(&mut self, gpu: &Gpu, target: &wgpu::TextureView, size: (u32, u32), view: &View) {
        let half_height = VIEW_HEIGHT / 2.0;
        let half_width = half_height * size.0 as f32 / size.1 as f32;
        let (left, right) = (view.camera.x - half_width, view.camera.x + half_width);
        let env = view.env.unwrap_or(&self.env);
        let uniform = GpuCamera {
            center: [view.camera.x, view.camera.y],
            half_size: [if view.mirrored { -half_width } else { half_width }, half_height],
            floor: view.floor,
            ceiling: view.ceiling.min(1e9),
            // Kept small, so that it stays precise. 7200 whole turns.
            time: view.time % (std::f32::consts::TAU / 3.5 * 7200.0),
            fade: FADE,
        };
        gpu.queue.write_buffer(&self.camera, 0, bytemuck::bytes_of(&uniform));

        let l = &mut self.loaded;
        let colors = l.scene.colors(env);
        if colors != l.colors {
            gpu.queue.write_buffer(&l.color_buffer, 0, bytemuck::cast_slice(&colors));
            l.colors = colors;
        }
        let section = Scene::section(left, right);
        let moved = l.section != Some(section);
        if moved {
            l.section = Some(section);
            l.scene.visible(section, &mut l.resting);
        }
        let had_moving = l.states.len() > 1;
        if moved || had_moving || l.scene.has_moving() {
            l.visible.clear();
            l.visible.extend_from_slice(&l.resting);
            l.scene.add_moving(env, (left, right), &mut l.visible, &mut l.states);
            write(gpu, &mut self.items, wgpu::BufferUsages::VERTEX, &l.visible);
            if write(gpu, &mut l.state_buffer, wgpu::BufferUsages::STORAGE, &l.states) {
                l.bind(gpu, &self.bind_layout, &self.atlas, &self.samplers, &self.camera);
            }
        }
        write(gpu, &mut self.middle, wgpu::BufferUsages::VERTEX, view.middle);
        write(gpu, &mut self.front, wgpu::BufferUsages::VERTEX, view.front);
        let split = l.scene.split(&l.visible);

        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_bind_group(0, &l.bind_group, &[]);
            pass.set_pipeline(&self.background);
            pass.draw(0..4, 0..1);

            pass.set_pipeline(&self.level);
            pass.set_vertex_buffer(0, self.items.slice(..));
            pass.draw(0..4, 0..split);
            if !view.middle.is_empty() {
                pass.set_pipeline(&self.single);
                pass.set_vertex_buffer(0, self.middle.slice(..));
                pass.draw(0..4, 0..view.middle.len() as u32);
                pass.set_pipeline(&self.level);
                pass.set_vertex_buffer(0, self.items.slice(..));
            }
            pass.draw(0..4, split..l.visible.len() as u32);

            pass.set_pipeline(&self.ground);
            pass.draw(0..4, 0..1);
            if !view.front.is_empty() {
                pass.set_pipeline(&self.single);
                pass.set_vertex_buffer(0, self.front.slice(..));
                pass.draw(0..4, 0..view.front.len() as u32);
            }
        }
        gpu.queue.submit([encoder.finish()]);
    }
}

impl Loaded {
    fn new(
        gpu: &Gpu,
        assets: &Assets,
        scene: Scene,
        layout: &wgpu::BindGroupLayout,
        atlas: &wgpu::TextureView,
        samplers: &[wgpu::Sampler; 2],
        camera: &wgpu::Buffer,
    ) -> Result<Self, Error> {
        let device = &gpu.device;
        let limits = device.limits();
        let limit = limits.max_buffer_size.min(limits.max_storage_buffer_binding_size);
        if size_of_val(&scene.sprites[..]) as u64 > limit {
            let count = scene.sprites.len();
            return Err(format!("level is too large for this GPU: {count} sprites").into());
        }
        // Buffers must not be empty, even if the level is.
        let contents: &[u8] = match &scene.sprites[..] {
            [] => &[0; 48],
            sprites => bytemuck::cast_slice(sprites),
        };
        let sprites = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sprites"),
            contents,
            usage: wgpu::BufferUsages::STORAGE,
        });
        let colors = scene.colors(&Env::new(&Level::default()));
        let color_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("colors"),
            contents: bytemuck::cast_slice(&colors),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let state_buffer = buffer_for(device, wgpu::BufferUsages::STORAGE, 1 << 12);
        let tiles = [("game_bg", scene.background), ("groundSquare", scene.ground)]
            .map(|(kind, number)| texture(gpu, kind, &[assets.tile(kind, number)], false));
        let bind_group = bind(
            device,
            layout,
            [camera, &sprites, &color_buffer, &state_buffer],
            [atlas, &tiles[0], &tiles[1]],
            samplers,
        );
        Ok(Self {
            scene,
            bind_group,
            sprites,
            tiles,
            color_buffer,
            colors,
            state_buffer,
            states: Vec::new(),
            section: None,
            resting: Vec::new(),
            visible: Vec::new(),
        })
    }

    fn bind(
        &mut self,
        gpu: &Gpu,
        layout: &wgpu::BindGroupLayout,
        atlas: &wgpu::TextureView,
        samplers: &[wgpu::Sampler; 2],
        camera: &wgpu::Buffer,
    ) {
        self.bind_group = bind(
            &gpu.device,
            layout,
            [camera, &self.sprites, &self.color_buffer, &self.state_buffer],
            [atlas, &self.tiles[0], &self.tiles[1]],
            samplers,
        );
    }
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    buffers: [&wgpu::Buffer; 4],
    textures: [&wgpu::TextureView; 3],
    samplers: &[wgpu::Sampler; 2],
) -> wgpu::BindGroup {
    let resources = buffers
        .map(|b| b.as_entire_binding())
        .into_iter()
        .chain(textures.map(wgpu::BindingResource::TextureView))
        .chain(samplers.iter().map(wgpu::BindingResource::Sampler));
    let entries: Vec<_> = resources
        .enumerate()
        .map(|(i, resource)| wgpu::BindGroupEntry { binding: i as u32, resource })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
}

fn buffer_for(device: &wgpu::Device, usage: wgpu::BufferUsages, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Fills a buffer and says whether it had to be replaced by a larger one.
fn write<T: Pod>(
    gpu: &Gpu,
    buffer: &mut wgpu::Buffer,
    usage: wgpu::BufferUsages,
    data: &[T],
) -> bool {
    let bytes: &[u8] = bytemuck::cast_slice(data);
    let grow = bytes.len() as u64 > buffer.size();
    if grow {
        *buffer = buffer_for(&gpu.device, usage, (bytes.len() as u64).next_power_of_two());
    }
    if !bytes.is_empty() {
        gpu.queue.write_buffer(buffer, 0, bytes);
    }
    grow
}

/// Uploads pictures of the same size together with smaller versions of them.
fn texture(gpu: &Gpu, name: &str, images: &[Image], array: bool) -> wgpu::TextureView {
    let (width, height) = (images[0].width, images[0].height);
    let levels = (width.min(height).ilog2() + 1).min(5);
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(name),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: images.len() as u32 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for (layer, image) in images.iter().enumerate() {
        let mut smaller;
        let mut image = image;
        for level in 0..levels {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer as u32 },
                    aspect: wgpu::TextureAspect::All,
                },
                &image.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(image.width * 4),
                    rows_per_image: None,
                },
                extent((image.width, image.height)),
            );
            if level + 1 < levels {
                smaller = halve(image);
                image = &smaller;
            }
        }
    }
    let dimension =
        if array { wgpu::TextureViewDimension::D2Array } else { wgpu::TextureViewDimension::D2 };
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(dimension),
        ..Default::default()
    })
}

fn halve(image: &Image) -> Image {
    let (width, height) = (image.width / 2, image.height / 2);
    let row = image.width as usize * 4;
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height as usize {
        let (upper, lower) = (&image.data[2 * y * row..][..row], &image.data[(2 * y + 1) * row..]);
        for x in 0..width as usize {
            for c in 0..4 {
                let i = x * 8 + c;
                let sum = [upper[i], upper[i + 4], lower[i], lower[i + 4]].map(u16::from);
                data.push(((sum.iter().sum::<u16>() + 2) / 4) as u8);
            }
        }
    }
    Image { width, height, data }
}

/// Picture in memory, for screenshots, tests and benchmarks without a window.
pub struct Offscreen {
    pub gpu: Gpu,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    size: (u32, u32),
}

impl Offscreen {
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    pub fn new(size: (u32, u32)) -> Result<Self, Error> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let gpu = Gpu::new(&instance, None)?;
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&Default::default());
        Ok(Self { gpu, texture, view, size })
    }

    /// Draws a frame and waits until the GPU has finished it.
    pub fn draw(&self, renderer: &mut Renderer, view: &View) -> Result<(), Error> {
        renderer.draw(&self.gpu, &self.view, self.size, view);
        self.wait()
    }

    fn wait(&self) -> Result<(), Error> {
        self.gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None })?;
        Ok(())
    }

    /// Returns the last frame as RGBA bytes, row by row from the top.
    pub fn pixels(&self) -> Result<Vec<u8>, Error> {
        let row = self.size.0 * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pixels"),
            size: u64::from(padded) * u64::from(self.size.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            extent(self.size),
        );
        self.gpu.queue.submit([encoder.finish()]);

        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        self.wait()?;
        receiver.recv()??;
        let data = buffer.get_mapped_range(..)?;
        Ok(data.chunks(padded as usize).flat_map(|r| &r[..row as usize]).copied().collect())
    }
}

fn extent((width, height): (u32, u32)) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}
