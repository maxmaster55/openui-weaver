//! Pinned widgets: replies kept on the desktop after their task, until the
//! user closes them. Each pin is an OpenUI [`Surface`] under a small header
//! (a grip to drag it by and a × to close it), saved as
//! `$XDG_CONFIG_HOME/weaver-overlay/pins/pin-<id>.json` (source, position,
//! width and the user's `$var` writes) so it survives a restart.
//!
//! A pin redraws only while it animates (`$t`) or on input; the daemon makes
//! only the pins take the pointer, and the keyboard only after a click.

use std::path::{Path, PathBuf};

use openui_lang::value::Value;
use openui_native::theme as tok;
use openui_native::{motion, NoTools, Surface};
use resvg::tiny_skia::{self, Paint, PixmapMut, Transform};
use serde_json::json;
use weaver_motion::Animated;

use crate::anchors::Rect;
use crate::library::{library, ANCHORS};

/// The header strip above a pin's surface: its grip and ×.
pub const HEADER: f64 = 28.0;
/// The header pill's height inside [`HEADER`] (the rest is the gap).
const BAR: f64 = 24.0;
/// The × button's diameter.
const CLOSE: f64 = 20.0;
/// The widget's inset inside its rounded backing.
pub const PAD: f64 = 16.0;
const RADIUS: f64 = 16.0;

/// One pinned widget.
pub struct Pin {
    pub id: u64,
    /// The reply's OpenUI Lang, as the model wrote it.
    pub source: String,
    /// Top-left of the header on screen.
    pub at: (f64, f64),
    pub surface: Surface,
    /// The header fades in over the shared 0.3 s UI spring (no bounce); the
    /// widget is already where the card was.
    alpha: Animated<f64>,
}

/// Where a press landed on a pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinHit {
    Close,
    /// The header: drags the pin.
    Grip,
    /// The widget itself.
    Body,
}

impl Pin {
    pub fn new(id: u64, source: String, at: (f64, f64), surface: Surface) -> Pin {
        Pin { id, source, at, surface, alpha: Animated::new(0.0, 1.0, motion::ui()) }
    }

    /// A pin rebuilt from its source, at rest, with the user's writes back.
    pub fn build(id: u64, source: String, at: (f64, f64), width: f64, state: Vec<(String, Value)>) -> Result<Pin, String> {
        let mut parsed = crate::source::UiSource::default();
        parsed.push(&source);
        let mut surface = Surface::new(library(), parsed.finish()?, width, Box::new(NoTools), true)?;
        surface.hosting(ANCHORS);
        surface.quiet();
        surface.restore(state);
        surface.settle();
        Ok(Pin::new(id, source, at, surface))
    }

    /// The whole pin: header and widget.
    pub fn rect(&self) -> Rect {
        Rect { x: self.at.0, y: self.at.1, w: self.surface.width().round() + 2.0 * PAD, h: HEADER + self.surface.height() + 2.0 * PAD }
    }

    /// The widget's top-left on screen.
    pub fn body_at(&self) -> (f64, f64) {
        (self.at.0 + PAD, self.at.1 + HEADER + PAD)
    }

    fn close_rect(&self) -> Rect {
        let r = self.rect();
        Rect { x: r.right() - 4.0 - CLOSE, y: r.y + (BAR - CLOSE) / 2.0, w: CLOSE, h: CLOSE }
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<PinHit> {
        let r = self.rect();
        if !r.contains(x, y) {
            return None;
        }
        Some(if self.close_rect().inflate(4.0).contains(x, y) {
            PinHit::Close
        } else if y < r.y + HEADER {
            PinHit::Grip
        } else {
            PinHit::Body
        })
    }

    /// What `pin-<id>.json` holds.
    pub fn to_json(&self) -> String {
        let state: Vec<_> = self.surface.state().into_iter().map(|(k, v)| json!([k, v.to_json()])).collect();
        json!({ "source": self.source, "x": self.at.0, "y": self.at.1, "width": self.surface.width(), "state": state }).to_string()
    }

    pub fn from_json(id: u64, text: &str) -> Result<Pin, String> {
        let j: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("pin {id}: {e}"))?;
        let num = |k: &str| j[k].as_f64().filter(|v| v.is_finite()).ok_or_else(|| format!("pin {id}: no number `{k}`"));
        let source = j["source"].as_str().ok_or_else(|| format!("pin {id}: no `source`"))?.to_owned();
        let state = j["state"]
            .as_array()
            .map(|a| a.iter().filter_map(|p| Some((p[0].as_str()?.to_owned(), Value::from_json(&p[1])))).collect())
            .unwrap_or_default();
        Pin::build(id, source, (num("x")?, num("y")?), num("width")?, state)
    }

    /// The header (a pill with a grip and a ×) and the widget, at `opacity`.
    fn draw(&mut self, target: &mut PixmapMut<'_>) -> Result<(), String> {
        let a = self.alpha.value().clamp(0.0, 1.0) as f32;
        let r = self.rect();
        let bar = Rect { x: r.x, y: r.y, w: r.w, h: BAR };
        fill(target, bar, BAR / 2.0, tok::SURFACE, a);
        let grip = Rect { x: r.x + r.w / 2.0 - 16.0, y: r.y + BAR / 2.0 - 2.0, w: 32.0, h: 4.0 };
        fill(target, grip, 2.0, tok::TEXT_DISABLED, a);
        let c = self.close_rect();
        fill(target, c, CLOSE / 2.0, tok::ELEVATED, a);
        let (cx, cy, d) = ((c.x + c.w / 2.0) as f32, (c.y + c.h / 2.0) as f32, 4.0f32);
        let mut pb = tiny_skia::PathBuilder::new();
        pb.move_to(cx - d, cy - d);
        pb.line_to(cx + d, cy + d);
        pb.move_to(cx + d, cy - d);
        pb.line_to(cx - d, cy + d);
        if let Some(path) = pb.finish() {
            let stroke = tiny_skia::Stroke { width: 1.6, line_cap: tiny_skia::LineCap::Round, ..tiny_skia::Stroke::default() };
            target.stroke_path(&path, &paint(tok::TEXT_SECONDARY, a), &stroke, Transform::identity(), None);
        }
        // An opaque backing, so the widget reads on any wallpaper.
        fill(target, Rect { y: r.y + HEADER, h: r.h - HEADER, ..r }, RADIUS, tok::SURFACE, 1.0);
        // Whole pixels, so text stays sharp.
        let (x, y) = self.body_at();
        self.surface.draw(target, Transform::from_translate(x.trunc() as f32, y.trunc() as f32), 1.0)
    }
}

fn paint(c: tok::Color, alpha: f32) -> Paint<'static> {
    let [r, g, b] = c.rgb();
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color_rgba8(r, g, b, (c.opacity() as f32 * alpha * 255.0).round() as u8);
    p
}

fn fill(target: &mut PixmapMut<'_>, r: Rect, radius: f64, c: tok::Color, alpha: f32) {
    if let Some(path) = crate::view::rounded_rect(r, radius) {
        target.fill_path(&path, &paint(c, alpha), tiny_skia::FillRule::Winding, Transform::identity(), None);
    }
}

/// The model asked for its reply to be pinned: a `$pin = true` statement.
pub fn declares_pin(source: &str) -> bool {
    source.lines().any(|l| l.split_whitespace().collect::<String>() == "$pin=true")
}

/// Every pin on screen, the last one on top.
#[derive(Default)]
pub struct Pins {
    list: Vec<Pin>,
    /// The pin the user clicked: it holds the keyboard.
    focused: Option<u64>,
    /// Where pins are saved; `None` keeps them in memory only (tests, renders).
    dir: Option<PathBuf>,
}

impl Pins {
    /// `$XDG_CONFIG_HOME/weaver-overlay/pins`.
    pub fn default_dir() -> Option<PathBuf> {
        crate::permissions::config_dir().map(|d| d.join("pins"))
    }

    /// The pins saved in `dir`. A file that no longer builds is reported and
    /// left in place, not deleted.
    pub fn load(dir: Option<PathBuf>) -> (Pins, Vec<String>) {
        let mut pins = Pins { dir, ..Pins::default() };
        let mut errors = Vec::new();
        let Some(entries) = pins.dir.as_deref().and_then(|d| std::fs::read_dir(d).ok()) else { return (pins, errors) };
        let mut found: Vec<(u64, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_prefix("pin-")?.strip_suffix(".json")?.parse().ok()?;
                Some((id, e.path()))
            })
            .collect();
        found.sort_by_key(|(id, _)| *id);
        for (id, path) in found {
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| Pin::from_json(id, &t)) {
                Ok(pin) => pins.list.push(pin),
                Err(e) => errors.push(format!("{}: {e}", path.display())),
            }
        }
        (pins, errors)
    }

    fn path(dir: &Path, id: u64) -> PathBuf {
        dir.join(format!("pin-{id}.json"))
    }

    /// Pin `surface` (showing `source`) with its header's top-left at `at`; saved at once.
    pub fn add(&mut self, source: String, at: (f64, f64), surface: Surface) -> Result<u64, String> {
        let id = self.list.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        self.list.push(Pin::new(id, source, at, surface));
        self.save(id)?;
        Ok(id)
    }

    /// Write pin `id`'s file (written whole, then renamed into place).
    pub fn save(&self, id: u64) -> Result<(), String> {
        let (Some(dir), Some(pin)) = (&self.dir, self.get(id)) else { return Ok(()) };
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = Pins::path(dir, id);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, pin.to_json()).and_then(|()| std::fs::rename(&tmp, &path)).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The × : the pin goes, and so does its file.
    pub fn close(&mut self, id: u64) -> Result<(), String> {
        self.list.retain(|p| p.id != id);
        if self.focused == Some(id) {
            self.focused = None;
        }
        let Some(dir) = &self.dir else { return Ok(()) };
        match std::fs::remove_file(Pins::path(dir, id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("removing pin {id}: {e}")),
            _ => Ok(()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn get(&self, id: u64) -> Option<&Pin> {
        self.list.iter().find(|p| p.id == id)
    }

    /// Move pin `id`'s header top-left to `at` (dragging it).
    pub fn move_to(&mut self, id: u64, at: (f64, f64)) {
        if let Some(p) = self.get_mut(id) {
            p.at = at;
        }
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Pin> {
        self.list.iter_mut().find(|p| p.id == id)
    }

    /// The topmost pin under `(x, y)`.
    pub fn hit(&self, x: f64, y: f64) -> Option<(u64, PinHit)> {
        self.list.iter().rev().find_map(|p| p.hit(x, y).map(|h| (p.id, h)))
    }

    /// Bring pin `id` to the top.
    pub fn raise(&mut self, id: u64) {
        if let Some(i) = self.list.iter().position(|p| p.id == id) {
            let p = self.list.remove(i);
            self.list.push(p);
        }
    }

    pub fn focused(&self) -> Option<u64> {
        self.focused
    }

    /// Give the keyboard to pin `id`, or (`None`) to nobody.
    pub fn focus(&mut self, id: Option<u64>) {
        self.focused = id.filter(|id| self.get(*id).is_some());
    }

    /// Some pin reads `$t`: it redraws every frame.
    pub fn animated(&self) -> bool {
        self.list.iter().any(|p| p.surface.animated())
    }

    /// True while any pin moves; a static, settled pin is false (no redraw).
    pub fn advance(&mut self, dt: f64) -> bool {
        let mut moving = false;
        for p in &mut self.list {
            moving |= p.alpha.advance(dt);
            moving |= p.surface.advance(dt);
        }
        moving
    }

    /// Jump fades and springs to rest (still renders).
    pub fn settle(&mut self) {
        for p in &mut self.list {
            p.alpha = Animated::resting(p.alpha.target(), motion::ui());
            p.surface.settle();
        }
    }

    /// Where each pin is: what takes the pointer, and what to redraw.
    pub fn rects(&self) -> Vec<Rect> {
        self.list.iter().map(Pin::rect).collect()
    }

    pub fn draw(&mut self, target: &mut PixmapMut<'_>) -> Result<(), String> {
        for p in &mut self.list {
            p.draw(target)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIAL: &str = "$r = 30\n$pin = true\nroot = Stack([Slider(\"r\", \"continuous\", 10, 60, 1, null, \"Radius\", null, $r), Canvas([Circle(120, 60, $r, \"chart2\")], 240, 120)])";
    const SPIN: &str = "root = Stack([Canvas([Arc(60, 60, 40, 0, $t * 90, \"chart3\", 4)], 120, 120)])";
    const NOTE: &str = "root = Stack([TextContent(\"Buy milk\")])";

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("weaver-pins-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn pins_in(d: &Path, sources: &[&str]) -> Pins {
        let mut pins = Pins { dir: Some(d.to_owned()), ..Pins::default() };
        for (i, s) in sources.iter().enumerate() {
            let p = Pin::build(0, (*s).to_owned(), (40.0 + 300.0 * i as f64, 60.0), 260.0, vec![]).unwrap();
            pins.add(p.source, p.at, p.surface).unwrap();
        }
        pins
    }

    #[test]
    fn a_pin_round_trips_its_state_and_place() {
        let d = dir("trip");
        let mut pins = pins_in(&d, &[DIAL]);
        let p = pins.get_mut(1).unwrap();
        p.surface.restore(vec![("$r".into(), Value::Num(64.0))]);
        p.at = (500.0, 320.0);
        pins.save(1).unwrap();
        let (back, errors) = Pins::load(Some(d.clone()));
        assert!(errors.is_empty(), "{errors:?}");
        let p = back.get(1).unwrap();
        assert_eq!((p.at, p.surface.width(), p.source.as_str()), ((500.0, 320.0), 260.0, DIAL));
        assert_eq!(p.surface.state().last(), Some(&("$r".to_owned(), Value::Num(64.0))));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn idle_pins_only_redraw_while_they_animate() {
        let mut pins = Pins::default();
        let note = Pin::build(1, NOTE.into(), (0.0, 0.0), 240.0, vec![]).unwrap();
        pins.list.push(note);
        pins.settle();
        assert!(!pins.animated() && !pins.advance(1.0 / 60.0), "a static pin asks for no frames");
        pins.list.push(Pin::build(2, SPIN.into(), (300.0, 0.0), 240.0, vec![]).unwrap());
        assert!(pins.animated() && pins.advance(1.0 / 60.0), "a pin reading $t ticks");
    }

    #[test]
    fn close_removes_the_pin_and_its_file() {
        let d = dir("close");
        let mut pins = pins_in(&d, &[NOTE, DIAL]);
        assert!(d.join("pin-1.json").exists() && d.join("pin-2.json").exists());
        pins.focus(Some(1));
        let x = pins.get(1).unwrap().close_rect();
        assert_eq!(pins.hit(x.x + 10.0, x.y + 10.0), Some((1, PinHit::Close)));
        pins.close(1).unwrap();
        assert!(!d.join("pin-1.json").exists() && d.join("pin-2.json").exists());
        assert_eq!((pins.len(), pins.focused()), (1, None));
        assert_eq!(Pins::load(Some(d.clone())).0.len(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_pin_drags_by_its_header_and_stays_on_screen() {
        use crate::drag::{Drag, Target};
        let d = dir("drag");
        let mut pins = pins_in(&d, &[NOTE]);
        let r = pins.get(1).unwrap().rect();
        let grab = (r.x + 30.0, r.y + 10.0);
        assert_eq!(pins.hit(grab.0, grab.1), Some((1, PinHit::Grip)));
        let mut drag = Drag::start(Target::Pin(1), grab, (r.x, r.y));
        assert_eq!(drag.to((grab.0 + 2.0, grab.1 + 1.0), (r.w, r.h), (1280.0, 800.0)), None, "a shaky click is no drag");
        let at = drag.to((grab.0 + 5000.0, grab.1 + 100.0), (r.w, r.h), (1280.0, 800.0)).unwrap();
        pins.move_to(1, at);
        assert_eq!(at, (1280.0 - r.w, r.y + 100.0), "clamped to the screen's right edge");
        pins.save(1).unwrap();
        assert_eq!(Pins::load(Some(d.clone())).0.get(1).unwrap().at, at);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_a_pin_statement_asks_for_a_pin() {
        assert!(declares_pin(DIAL) && declares_pin("$pin  =  true"));
        assert!(!declares_pin(NOTE) && !declares_pin("$pin = false") && !declares_pin("x = \"$pin = true\" + 1"));
    }

    #[test]
    fn hits_find_the_grip_the_body_and_the_top_pin() {
        let mut pins = Pins::default();
        pins.list.push(Pin::build(1, NOTE.into(), (0.0, 0.0), 240.0, vec![]).unwrap());
        pins.list.push(Pin::build(2, NOTE.into(), (100.0, 10.0), 240.0, vec![]).unwrap());
        assert_eq!(pins.hit(120.0, 20.0), Some((2, PinHit::Grip)));
        assert_eq!(pins.hit(50.0, 40.0), Some((1, PinHit::Body)));
        pins.raise(1);
        assert_eq!(pins.hit(120.0, 40.0), Some((1, PinHit::Body)));
        assert_eq!(pins.hit(900.0, 900.0), None);
    }
}
