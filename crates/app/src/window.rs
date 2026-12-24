//! The window: input, frames, and switching between menu and level.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use ferrohop_render::{Assets, Error, Gpu, Renderer, Scene};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, OwnedDisplayHandle};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

use crate::audio::{Audio, Song};
use crate::install::Install;
use crate::library::{Item, Progress, Support};
use crate::menu::Menu;
use crate::session::Session;

/// Opens the menu, or directly the first item if `play` is set.
pub fn run(
    install: Option<&Install>,
    assets: Assets,
    items: Vec<Item>,
    play: bool,
) -> Result<(), Error> {
    let event_loop = EventLoop::new()?;
    let items = Arc::new(items);
    let (sender, checked) = channel();
    let to_check = items.clone();
    // Reading all levels takes a moment, so the notes in the menu come later.
    std::thread::spawn(move || {
        for (i, item) in to_check.iter().enumerate() {
            let result = item.load().map(|level| Support::of(&level));
            if let Ok(support) = result
                && sender.send((i, support)).is_err()
            {
                return;
            }
        }
    });
    // The menu does not wait for its music either.
    let menu_song = Arc::new(OnceLock::new());
    if let Some(path) = install.map(|i| i.resources.join("menuLoop.mp3")) {
        let slot = menu_song.clone();
        std::thread::spawn(move || {
            if let Ok(song) = Song::load(&path) {
                let _ = slot.set(song);
            }
        });
    }
    let volume = 0.6;
    let mut app = App {
        display: event_loop.owned_display_handle(),
        support: vec![None; items.len()],
        items,
        checked,
        assets,
        audio: Audio::new(volume),
        volume,
        menu_song,
        menu_playing: false,
        progress: Progress::load(),
        menu: Menu::default(),
        session: None,
        direct: play,
        output: None,
        cursor: (0.5, 0.5),
        started: Instant::now(),
        last_frame: Instant::now(),
        error: None,
    };
    event_loop.run_app(&mut app)?;
    app.save_progress();
    app.error.map_or(Ok(()), Err)
}

/// Keys by what is printed on them, so that they fit every keyboard layout.
#[derive(Clone, Copy, PartialEq)]
enum Input {
    Char(char),
    Space,
    Enter,
    Escape,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    F11,
}

impl Input {
    fn from(key: &Key) -> Option<Self> {
        Some(match key {
            Key::Character(text) => Self::Char(text.chars().next()?.to_ascii_lowercase()),
            Key::Named(NamedKey::Space) => Self::Space,
            Key::Named(NamedKey::Enter) => Self::Enter,
            Key::Named(NamedKey::Escape) => Self::Escape,
            Key::Named(NamedKey::ArrowUp) => Self::Up,
            Key::Named(NamedKey::ArrowDown) => Self::Down,
            Key::Named(NamedKey::PageUp) => Self::PageUp,
            Key::Named(NamedKey::PageDown) => Self::PageDown,
            Key::Named(NamedKey::Home) => Self::Home,
            Key::Named(NamedKey::End) => Self::End,
            Key::Named(NamedKey::F11) => Self::F11,
            _ => return None,
        })
    }
}

struct Output {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    renderer: Renderer,
    counted_since: Instant,
    frames: u32,
}

impl Output {
    fn new(
        event_loop: &ActiveEventLoop,
        display: OwnedDisplayHandle,
        assets: &Assets,
    ) -> Result<Self, Error> {
        let window = Window::default_attributes().with_title("ferrohop");
        let window = Arc::new(event_loop.create_window(window)?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(display),
        ));
        let surface = instance.create_surface(window.clone())?;
        let gpu = Gpu::new(&instance, Some(&surface))?;
        println!("ferrohop {} on {}", env!("CARGO_PKG_VERSION"), gpu.name());

        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or("the GPU cannot draw to this window")?;
        // Level colours are meant to be mixed as they are, without sRGB conversion.
        config.format = config.format.remove_srgb_suffix();
        config.present_mode = wgpu::PresentMode::AutoVsync;
        // Less waiting between a press and its effect on the screen.
        config.desired_maximum_frame_latency = 1;
        surface.configure(&gpu.device, &config);
        let renderer = Renderer::new(&gpu, config.format, assets)?;
        Ok(Self {
            window,
            surface,
            config,
            gpu,
            renderer,
            counted_since: Instant::now(),
            frames: 0,
        })
    }

    fn aspect(&self) -> f32 {
        self.config.width as f32 / self.config.height as f32
    }

    fn draw(&mut self, view: &ferrohop_render::View) -> Result<(), Error> {
        use wgpu::CurrentSurfaceTexture as Next;
        let (texture, outdated) = match self.surface.get_current_texture() {
            Next::Success(texture) => (texture, false),
            Next::Suboptimal(texture) => (texture, true),
            Next::Timeout | Next::Occluded => return Ok(()),
            Next::Outdated | Next::Lost => {
                self.surface.configure(&self.gpu.device, &self.config);
                return Ok(());
            }
            Next::Validation => return Err("cannot draw to the window".into()),
        };
        let target = texture.texture.create_view(&Default::default());
        let size = (self.config.width, self.config.height);
        self.renderer.draw(&self.gpu, &target, size, view);
        // On Wayland this holds the next frame back until the screen wants one.
        if self.config.present_mode == wgpu::PresentMode::AutoVsync {
            self.window.pre_present_notify();
        }
        self.gpu.queue.present(texture);
        if outdated {
            self.surface.configure(&self.gpu.device, &self.config);
        }
        self.frames += 1;
        let elapsed = self.counted_since.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let fps = f64::from(self.frames) / elapsed.as_secs_f64();
            self.window.set_title(&format!("ferrohop - {fps:.0} FPS"));
            (self.counted_since, self.frames) = (Instant::now(), 0);
        }
        Ok(())
    }
}

/// A level that is open, and its number in the list.
struct Open {
    session: Session,
    number: usize,
    /// Whether the result of this attempt has been saved.
    saved: bool,
}

struct App {
    display: OwnedDisplayHandle,
    items: Arc<Vec<Item>>,
    support: Vec<Option<Support>>,
    checked: Receiver<(usize, Support)>,
    assets: Assets,
    audio: Audio,
    volume: f32,
    menu_song: Arc<OnceLock<Arc<Song>>>,
    menu_playing: bool,
    progress: Progress,
    menu: Menu,
    session: Option<Open>,
    /// Start with a level and quit instead of returning to the menu.
    direct: bool,
    output: Option<Output>,
    /// Place of the mouse, from 0 to 1.
    cursor: (f32, f32),
    started: Instant,
    last_frame: Instant,
    error: Option<Error>,
}

impl App {
    fn start(&mut self, number: usize) -> Result<(), Error> {
        let (Some(item), Some(output)) = (self.items.get(number), &mut self.output) else {
            return Ok(());
        };
        // Decode the song and prepare the level at the same time.
        let (song, level) = std::thread::scope(|scope| {
            let song = scope.spawn(|| item.song.as_ref().map(|p| Song::load(p)));
            (song.join().ok().flatten(), item.load())
        });
        let level = match level {
            Ok(level) => level,
            Err(e) => {
                self.menu.message = format!("Cannot open {}: {e}", item.name);
                return Ok(());
            }
        };
        if Support::of(&level).platformer {
            self.menu.message = "Platformer levels cannot be played yet.".into();
            return if self.direct { Err(self.menu.message.clone().into()) } else { Ok(()) };
        }
        let song = song.and_then(|s| s.inspect_err(|e| eprintln!("{e}")).ok());
        output.renderer.load(&output.gpu, &self.assets, Scene::new(&level, &self.assets))?;
        let mut session = Session::new(&level, item.name.clone());
        session.attempt = self.progress.get(&item.key).attempts + 1;
        self.audio.play(song, session.song_position(), false);
        self.menu_playing = false;
        self.session = Some(Open { session, number, saved: false });
        self.last_frame = Instant::now();
        Ok(())
    }

    fn leave(&mut self, event_loop: &ActiveEventLoop) -> Result<(), Error> {
        self.save_progress();
        self.session = None;
        if self.direct {
            event_loop.exit();
            return Ok(());
        }
        self.audio.pause();
        if let Some(output) = &mut self.output {
            let empty = Scene::new(&Default::default(), &self.assets);
            output.renderer.load(&output.gpu, &self.assets, empty)?;
        }
        Ok(())
    }

    /// Saves the result of the current attempt, at most once.
    fn save_progress(&mut self) {
        let Some(open) = &mut self.session else { return };
        if std::mem::replace(&mut open.saved, true) {
            return;
        }
        let s = &open.session;
        self.progress.update(&self.items[open.number].key, |r| {
            r.attempts = r.attempts.saturating_add(1);
            let best = if s.practice { &mut r.practice } else { &mut r.normal };
            *best = (*best).max(s.percent());
            if s.game.finished && !s.practice {
                r.coins = r.coins.max(s.coins);
            }
        });
    }

    fn change_volume(&mut self, by: f32) {
        self.volume = (self.volume + by).clamp(0.0, 1.0);
        self.audio.set_volume(self.volume);
        self.menu.message = format!("Volume {:.0}%", self.volume * 100.0);
    }

    fn key(&mut self, event_loop: &ActiveEventLoop, event: &KeyEvent) -> Result<(), Error> {
        let Some(key) = Input::from(&event.logical_key) else { return Ok(()) };
        let pressed = event.state == ElementState::Pressed;
        if let Some(open) = &mut self.session
            && matches!(key, Input::Space | Input::Up | Input::Char('w'))
        {
            open.session.hold(pressed);
            return Ok(());
        }
        if !pressed {
            return Ok(());
        }
        match key {
            Input::Char('+' | '=') => {
                self.change_volume(0.1);
                return Ok(());
            }
            Input::Char('-') => {
                self.change_volume(-0.1);
                return Ok(());
            }
            Input::Char('v') if !event.repeat => {
                if let Some(o) = &mut self.output {
                    o.config.present_mode = match o.config.present_mode {
                        wgpu::PresentMode::AutoVsync => wgpu::PresentMode::AutoNoVsync,
                        _ => wgpu::PresentMode::AutoVsync,
                    };
                    o.surface.configure(&o.gpu.device, &o.config);
                }
                return Ok(());
            }
            Input::F11 if !event.repeat => {
                if let Some(o) = &self.output {
                    let full = o.window.fullscreen().is_none();
                    let mode = winit::window::Fullscreen::Borderless(None);
                    o.window.set_fullscreen(full.then_some(mode));
                }
                return Ok(());
            }
            _ => {}
        }
        if self.session.is_some() {
            if !event.repeat { self.level_key(event_loop, key) } else { Ok(()) }
        } else {
            let count = self.items.len();
            match key {
                Input::Down => self.menu.select(1, count),
                Input::Up => self.menu.select(-1, count),
                Input::PageDown => self.menu.select(8, count),
                Input::PageUp => self.menu.select(-8, count),
                Input::Home => self.menu.select(isize::MIN, count),
                Input::End => self.menu.select(isize::MAX, count),
                Input::Enter | Input::Space if !event.repeat => {
                    return self.start(self.menu.selected);
                }
                Input::Escape if !event.repeat => event_loop.exit(),
                _ => {}
            }
            Ok(())
        }
    }

    fn level_key(&mut self, event_loop: &ActiveEventLoop, key: Input) -> Result<(), Error> {
        let Some(open) = &mut self.session else { return Ok(()) };
        let s = &mut open.session;
        let finished = s.game.finished;
        match key {
            Input::Escape | Input::Enter | Input::Char('q') if finished => {
                return self.leave(event_loop);
            }
            Input::Char('q') if s.paused => return self.leave(event_loop),
            Input::Escape => {
                s.paused = !s.paused;
                if s.paused { self.audio.pause() } else { self.audio.resume() }
            }
            Input::Char('r') | Input::Char('p') => {
                self.save_progress();
                if let Some(open) = &mut self.session {
                    open.saved = false;
                    let s = &mut open.session;
                    s.paused = false;
                    if key == Input::Char('p') {
                        s.set_practice(!s.practice);
                    } else {
                        s.restart();
                    }
                    self.audio.follow(s.song_position());
                    self.audio.resume();
                }
            }
            Input::Char('z') => s.add_checkpoint(),
            Input::Char('x') => s.remove_checkpoint(),
            _ => {}
        }
        Ok(())
    }

    fn click(&mut self, pressed: bool) -> Result<(), Error> {
        if let Some(open) = &mut self.session {
            open.session.hold(pressed);
            return Ok(());
        }
        let Some(output) = &self.output else { return Ok(()) };
        let hit = self.menu.at(self.cursor, output.aspect(), self.items.len());
        match hit {
            Some(i) if pressed => {
                self.menu.selected = i;
                self.start(i)
            }
            _ => Ok(()),
        }
    }

    fn frame(&mut self) -> Result<(), Error> {
        while let Ok((i, support)) = self.checked.try_recv() {
            self.support[i] = Some(support);
        }
        let now = Instant::now();
        // After a hitch or while hidden, do not jump far ahead.
        let time = (now - self.last_frame).min(Duration::from_millis(50)).as_secs_f32();
        self.last_frame = now;

        let Some(output) = &mut self.output else { return Ok(()) };
        let Some(open) = &mut self.session else {
            if !self.menu_playing
                && let Some(song) = self.menu_song.get()
            {
                self.audio.play(Some(song.clone()), 0.0, true);
                self.menu_playing = true;
            }
            let time = self.started.elapsed().as_secs_f32();
            return self.menu.with_view(
                &self.assets,
                &self.items,
                &self.support,
                &self.progress,
                time,
                |view| output.draw(view),
            );
        };
        let was_over = open.session.game.dead() || open.session.game.finished;
        let again = open.session.advance(time);
        if again {
            open.saved = false;
            self.audio.follow(open.session.song_position());
            self.audio.resume();
        } else if !open.session.paused && !was_over {
            self.audio.follow(open.session.song_position());
        }
        let aspect = output.aspect();
        open.session.with_view(&self.assets, aspect, |view| output.draw(view))?;
        let dead = open.session.game.dead();
        if !was_over && (dead || open.session.game.finished) {
            if dead {
                self.audio.pause();
            }
            self.save_progress();
        }
        Ok(())
    }

    fn stop_on_error(&mut self, event_loop: &ActiveEventLoop, result: Result<(), Error>) {
        if let Err(e) = result {
            self.error = Some(e);
            event_loop.exit();
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.output.is_some() {
            return;
        }
        let result =
            Output::new(event_loop, self.display.clone(), &self.assets).and_then(|output| {
                self.output = Some(output);
                if self.direct { self.start(0) } else { Ok(()) }
            });
        self.stop_on_error(event_loop, result);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let result = match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
                Ok(())
            }
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                if let Some(o) = &mut self.output {
                    (o.config.width, o.config.height) = (size.width, size.height);
                    o.surface.configure(&o.gpu.device, &o.config);
                    o.window.request_redraw();
                }
                Ok(())
            }
            WindowEvent::KeyboardInput { event, .. } => self.key(event_loop, &event),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                self.click(state == ElementState::Pressed)
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(o) = &self.output {
                    let part = |value: f64, size: u32| (value / f64::from(size)) as f32;
                    self.cursor =
                        (part(position.x, o.config.width), part(position.y, o.config.height));
                }
                Ok(())
            }
            WindowEvent::MouseWheel { delta, .. } if self.session.is_none() => {
                let y = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32,
                };
                if y != 0.0 {
                    self.menu.select(if y < 0.0 { 1 } else { -1 }, self.items.len());
                }
                Ok(())
            }
            WindowEvent::Focused(false) => {
                if let Some(open) = &mut self.session {
                    open.session.hold(false);
                    if !open.session.game.finished {
                        open.session.paused = true;
                        self.audio.pause();
                    }
                }
                Ok(())
            }
            WindowEvent::RedrawRequested => {
                let result = self.frame();
                if let Some(o) = &self.output {
                    o.window.request_redraw();
                }
                result
            }
            _ => Ok(()),
        };
        self.stop_on_error(event_loop, result);
    }
}
