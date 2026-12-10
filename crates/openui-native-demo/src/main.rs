//! Streams a bundled OpenUI reply into a window chunk by chunk, as a model
//! would, drawn by openui-native. `--gif <path>` renders the same run
//! headless instead (no display needed).

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use openui_lang::parser::StreamParser;
use openui_lang::runtime::ActionEvent;
use openui_native::node::Hit;
use openui_native::{library, Key, NoTools, Surface};
use tiny_skia::Pixmap;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::{Window, WindowId};

const REPLY: &str = include_str!("../assets/reply.oui");
const MARGIN: f64 = 24.0;
const WIDTH: f64 = 560.0;
/// Characters per streamed chunk and the gap between chunks: roughly a fast model.
const CHUNK: usize = 28;
const CHUNK_EVERY: Duration = Duration::from_millis(70);

/// The reply arriving piece by piece.
struct Stream {
    parser: StreamParser<'static>,
    sent: usize,
}

impl Stream {
    fn new() -> Stream {
        Stream { parser: StreamParser::new(library()), sent: 0 }
    }

    fn done(&self) -> bool {
        self.sent >= REPLY.len()
    }

    /// Feeds the next chunk; returns the newest parse.
    fn next(&mut self) -> openui_lang::parser::ParseResult {
        let mut end = (self.sent + CHUNK).min(REPLY.len());
        while !REPLY.is_char_boundary(end) {
            end += 1;
        }
        let chunk = &REPLY[self.sent..end];
        self.sent = end;
        self.parser.push(chunk, self.done())
    }
}

/// The page behind the surface.
fn page() -> tiny_skia::Color {
    tiny_skia::Color::from_rgba8(10, 10, 10, 255)
}

/// The scripted run the GIF shows: the reply streams and settles, then a user
/// types a follow-up and presses Send. `frame` sees the surface once per
/// frame; returns what Send emitted.
fn script(dt: f64, mut frame: impl FnMut(&mut Surface) -> Result<(), String>) -> Result<Vec<ActionEvent>, String> {
    let mut stream = Stream::new();
    let mut surface = Surface::new(library(), stream.next(), WIDTH, Box::new(NoTools), true)?;
    let mut since_chunk = 0.0;
    while !stream.done() {
        since_chunk += dt;
        if since_chunk >= CHUNK_EVERY.as_secs_f64() {
            since_chunk = 0.0;
            surface.update(stream.next());
        }
        surface.advance(dt);
        frame(&mut surface)?;
    }
    let mut rest = 0.0;
    while surface.advance(dt) || rest < 1.0 {
        rest += dt;
        frame(&mut surface)?;
    }
    let (x, y) = centre_of(&surface, |h| matches!(h, Hit::Edit(_))).ok_or("no input in the demo reply")?;
    surface.press(x, y);
    for c in "why Tuesday?".chars() {
        surface.key(Key::Char(c));
        for _ in 0..2 {
            surface.advance(dt);
            frame(&mut surface)?;
        }
    }
    let (x, y) = centre_of(&surface, |h| matches!(h, Hit::Button { label, .. } if label == "Send")).ok_or("no Send button")?;
    let sent = surface.press(x, y);
    let mut rest = 0.0;
    while rest < 1.0 {
        rest += dt;
        surface.advance(dt);
        frame(&mut surface)?;
    }
    Ok(sent)
}

/// Encodes frames as they are drawn. A frame equal to the one before only
/// lengthens that one's delay, so still stretches cost nothing.
fn headless(path: &str) -> Result<(), String> {
    const FPS: u16 = 25;
    let dt = 1.0 / f64::from(FPS);
    // The canvas size must be fixed before the first frame: a cheap layout-only pass finds it.
    let mut tallest: f64 = 0.0;
    script(dt, |s| {
        tallest = tallest.max(s.height());
        Ok(())
    })?;
    let (width, height) = ((WIDTH + 2.0 * MARGIN) as u16, (tallest.ceil() + 2.0 * MARGIN) as u16);
    let file = std::fs::File::create(path).map_err(|e| format!("{path}: {e}"))?;
    let mut enc = gif::Encoder::new(file, width, height, &[]).map_err(|e| e.to_string())?;
    enc.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
    let mut canvas = Pixmap::new(u32::from(width), u32::from(height)).ok_or("empty canvas")?;
    let mut held: Option<(Vec<u8>, u16)> = None;
    let (mut drawn, mut written) = (0, 0);
    let mut write = |rgba: &mut Vec<u8>, delay: u16| -> Result<(), String> {
        let mut frame = gif::Frame::from_rgba_speed(width, height, rgba, 10);
        frame.delay = delay;
        written += 1;
        enc.write_frame(&frame).map_err(|e| e.to_string())
    };
    let sent = script(dt, |s| {
        canvas.fill(page());
        s.draw(&mut canvas.as_mut(), tiny_skia::Transform::from_translate(MARGIN as f32, MARGIN as f32), 1.0)?;
        drawn += 1;
        match &mut held {
            Some((rgba, delay)) if rgba.as_slice() == canvas.data() => *delay += 100 / FPS,
            _ => {
                if let Some((mut rgba, delay)) = held.replace((canvas.data().to_vec(), 100 / FPS)) {
                    write(&mut rgba, delay)?;
                }
            }
        }
        Ok(())
    })?;
    if let Some((mut rgba, delay)) = held {
        write(&mut rgba, delay)?;
    }
    for e in sent {
        println!("event: {} {:?}", e.kind, e.message);
    }
    println!("{path}: {drawn} frames drawn, {written} written, {width}x{height}");
    Ok(())
}

fn centre_of(surface: &Surface, pick: impl Fn(&Hit) -> bool) -> Option<(f64, f64)> {
    let (_, r) = surface.hits().into_iter().find(|(h, _)| pick(h))?;
    Some((r.x + r.width / 2.0, r.y + r.height / 2.0))
}

/// Before the window exists there is nothing to draw into.
enum App {
    Starting,
    Running(Box<Running>),
    Failed(String),
}

struct Running {
    window: Rc<Window>,
    buffer: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    surface: Surface,
    stream: Stream,
    next_chunk: Instant,
    last_frame: Instant,
    cursor: (f64, f64),
    /// Window-sized, reused while the window keeps its size.
    device: Option<Pixmap>,
}

impl Running {
    fn open(event_loop: &ActiveEventLoop) -> Result<Running, String> {
        let attrs = Window::default_attributes()
            .with_title("openui-native demo")
            .with_inner_size(winit::dpi::LogicalSize::new(WIDTH + 2.0 * MARGIN, 860.0));
        let window = Rc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let buffer = softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        let mut stream = Stream::new();
        let width = window.inner_size().width as f64 / window.scale_factor() - 2.0 * MARGIN;
        let surface = Surface::new(library(), stream.next(), width, Box::new(NoTools), true)?;
        let now = Instant::now();
        Ok(Running { window, buffer, surface, stream, next_chunk: now + CHUNK_EVERY, last_frame: now, cursor: (0.0, 0.0), device: None })
    }

    fn redraw(&mut self) -> Result<bool, String> {
        let now = Instant::now();
        if !self.stream.done() && now >= self.next_chunk {
            self.surface.update(self.stream.next());
            self.next_chunk = now + CHUNK_EVERY;
        }
        let moving = self.surface.advance((now - self.last_frame).as_secs_f64().min(0.05));
        self.last_frame = now;
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return Ok(moving) };
        self.buffer.resize(w, h).map_err(|e| e.to_string())?;
        let scale = self.window.scale_factor() as f32;
        let device = match self.device.take() {
            Some(d) if (d.width(), d.height()) == (size.width, size.height) => d,
            _ => Pixmap::new(size.width, size.height).ok_or("empty window")?,
        };
        let device = self.device.insert(device);
        device.fill(page());
        let at = tiny_skia::Transform::from_scale(scale, scale).pre_translate(MARGIN as f32, MARGIN as f32);
        self.surface.draw(&mut device.as_mut(), at, 1.0)?;
        let mut buf = self.buffer.buffer_mut().map_err(|e| e.to_string())?;
        for (dst, px) in buf.iter_mut().zip(device.pixels()) {
            *dst = (u32::from(px.red()) << 16) | (u32::from(px.green()) << 8) | u32::from(px.blue());
        }
        self.window.pre_present_notify();
        buf.present().map_err(|e| e.to_string())?;
        Ok(moving || !self.stream.done())
    }

    fn event(&mut self, event: WindowEvent, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let scale = self.window.scale_factor();
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => self.surface.resize(f64::from(size.width) / scale - 2.0 * MARGIN),
            // Nothing draws hover, so a pointer move only records where a press would land.
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x / scale - MARGIN, position.y / scale - MARGIN);
                return Ok(());
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                for e in self.surface.press(self.cursor.0, self.cursor.1) {
                    println!("event: {} {:?} form={:?}", e.kind, e.message, e.form_name);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let key = match (&event.logical_key, &event.text) {
                    (WKey::Named(NamedKey::Backspace), _) => Some(Key::Backspace),
                    (WKey::Named(NamedKey::Enter), _) => Some(Key::Enter),
                    (WKey::Named(NamedKey::Escape), _) => Some(Key::Escape),
                    (_, Some(t)) => t.chars().next().filter(|c| !c.is_control()).map(Key::Char),
                    _ => None,
                };
                if let Some(k) = key {
                    self.surface.key(k);
                }
            }
            WindowEvent::RedrawRequested => {
                if self.redraw()? {
                    self.window.request_redraw();
                    event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_chunk.min(Instant::now() + Duration::from_millis(16))));
                } else {
                    event_loop.set_control_flow(ControlFlow::Wait);
                }
                return Ok(());
            }
            _ => return Ok(()),
        }
        self.window.request_redraw();
        Ok(())
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if matches!(self, App::Starting) {
            *self = match Running::open(event_loop) {
                Ok(r) => {
                    r.window.request_redraw();
                    App::Running(Box::new(r))
                }
                Err(e) => {
                    event_loop.exit();
                    App::Failed(e)
                }
            };
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if let App::Running(r) = self {
            if let Err(e) = r.event(event, event_loop) {
                event_loop.exit();
                *self = App::Failed(e);
            }
        }
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, path] if flag == "--gif" => headless(path),
        [] => {
            // winit picks Wayland when WAYLAND_DISPLAY is set, X11 otherwise.
            let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
            let mut app = App::Starting;
            event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
            match app {
                App::Failed(e) => Err(e),
                _ => Ok(()),
            }
        }
        _ => Err("usage: openui-native-demo [--gif <out.gif>]".into()),
    }
}
