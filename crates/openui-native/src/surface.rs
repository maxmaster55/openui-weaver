//! A live OpenUI reply: the openui-lang runtime (state store, action plans),
//! what has focus, the springs, and the pixels.

use std::collections::HashMap;

use openui_lang::library::Library;
use openui_lang::parser::{IssueCode, ParseResult};
use openui_lang::runtime::{ActionEvent, Runtime, ToolProvider};
use openui_lang::value::{Element, Value};
use resvg::usvg;
use tiny_skia::{Pixmap, PixmapMut, PixmapPaint, Transform};
use weaver_layout::{AnimatedLayout, Rect};
use weaver_motion::Animated;

use crate::build::{unsupported, Builder, Exact, Numbers, KNOB};
use crate::motion;
use crate::node::{Field, Hit, MotionView, Node, Placed, Still};
use crate::text::fonts;

/// What has the keyboard. One field at a time.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Focus {
    #[default]
    Idle,
    Editing { field: Field },
    Choosing { field: Field },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Enter,
    Escape,
}

/// What [`Focus`] reacts to.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    Press(Option<Hit>),
    Key(Key),
}

impl Focus {
    pub(crate) fn reduce(self, event: &Event) -> Focus {
        match (self, event) {
            (_, Event::Press(Some(Hit::Edit(field)))) => Focus::Editing { field: field.clone() },
            (Focus::Choosing { field: open }, Event::Press(Some(Hit::OpenSelect(field)))) if open == *field => Focus::Idle,
            (_, Event::Press(Some(Hit::OpenSelect(field)))) => Focus::Choosing { field: field.clone() },
            (Focus::Editing { field }, Event::Key(Key::Enter)) if field.component == "TextArea" => Focus::Editing { field },
            (_, Event::Press(_) | Event::Key(Key::Escape | Key::Enter)) => Focus::Idle,
            (focus, Event::Key(_)) => focus,
        }
    }
}

/// Host tools for `Query`/`Mutation` statements. Without a host, a reply that
/// calls tools fails loudly at mount.
pub struct NoTools;

impl ToolProvider for NoTools {
    fn call(&mut self, tool: &str, _: &Value) -> Option<Value> {
        // Replies come from a model: an unknown tool is bad input, not a host bug, so it must not crash the host.
        eprintln!("openui-native: reply called tool `{tool}`, but this host has no tools");
        None
    }
}

/// A user write, replayed when a streamed update remounts the runtime.
#[derive(Clone, Debug)]
enum Edit {
    Field { form: Option<String>, component: &'static str, name: String, value: Value },
    State { name: String, value: Value },
}

struct Motion {
    layout: AnimatedLayout<String>,
    reveal: HashMap<String, Animated<f64>>,
    numbers: HashMap<String, Animated<f64>>,
    /// Seconds since the text last changed; drives the caret blink.
    since_edit: f64,
}

/// A caret stays lit this long after typing, then blinks with this period.
const CARET_HOLD: f64 = 0.5;
const CARET_PERIOD: f64 = 1.06;

/// Caret opacity `t` seconds after the last edit: on, then a soft square wave.
fn caret_alpha(t: f64) -> f64 {
    if t < CARET_HOLD {
        return 1.0;
    }
    let phase = ((t - CARET_HOLD) / CARET_PERIOD).fract();
    // Half on, half off, with a short fade at each edge.
    let edge = 0.08;
    if phase < 0.5 - edge {
        1.0
    } else if phase < 0.5 {
        (0.5 - phase) / edge
    } else if phase < 1.0 - edge {
        0.0
    } else {
        (phase - (1.0 - edge)) / edge
    }
}

impl MotionView for Motion {
    fn rect(&self, key: &str) -> Option<Rect> {
        self.layout.rect(&key.to_string())
    }
    fn reveal(&self, key: &str) -> f64 {
        self.reveal.get(key).map_or(1.0, Animated::value)
    }
    fn caret(&self) -> f64 {
        caret_alpha(self.since_edit)
    }
}

impl Numbers for Motion {
    fn shown(&self, key: &str, _target: f64) -> f64 {
        // A number seen for the first time counts up from zero.
        self.numbers.get(key).map_or(0.0, Animated::value)
    }
}

pub struct Surface {
    library: &'static Library,
    runtime: Runtime<'static>,
    tools: Box<dyn ToolProvider>,
    width: f64,
    focus: Focus,
    tabs: HashMap<String, String>,
    edits: Vec<Edit>,
    motion: Option<Motion>,
    /// Parse issues, drawn as notes under the reply instead of being dropped.
    issues: Vec<String>,
    /// Components the host draws itself, left out of the surface.
    host: &'static [&'static str],
    /// Leave out what cannot be drawn (unknown components, parse notes)
    /// instead of showing `unsupported:` notes: for end users, not authors.
    quiet: bool,
    placed: Placed,
    /// The last rasterised frame; its buffer is reused at the same size.
    raster: Option<Pixmap>,
    /// `raster` no longer shows the current layout and springs.
    dirty: bool,
    /// Dark (0) to light (1) tokens; see [`crate::theme::with_light`].
    light: f64,
    /// Seconds since shown, as `$t`; `None` when the reply never reads `$t`
    /// (then nothing redraws until state changes).
    clock: Option<f64>,
    /// The slider being dragged and its track.
    sliding: Option<(Field, f64, f64, f64, Rect)>,
}

/// The reply reads `$t`: the parser declares every `$name` it reads.
fn timed(result: &ParseResult) -> bool {
    result.state.iter().any(|(k, _)| k == "$t")
}

/// Unknown components always show; other issues only once the reply is complete,
/// since a half-streamed statement is legitimately missing arguments.
fn issues(result: &ParseResult) -> Vec<String> {
    result
        .errors
        .iter()
        .filter(|i| i.code == IssueCode::UnknownComponent || !result.incomplete)
        .map(|i| match i.code {
            IssueCode::UnknownComponent => i.component.clone(),
            code => format!("{} ({} in {})", i.component, code.as_str(), i.statement_id.as_deref().unwrap_or("reply")),
        })
        .collect()
}

impl Surface {
    /// `animate: false` draws every frame at rest (golden tests, still renders).
    pub fn new(library: &'static Library, result: ParseResult, width: f64, tools: Box<dyn ToolProvider>, animate: bool) -> Result<Surface, String> {
        fonts()?;
        let mut tools = tools;
        let issues = issues(&result);
        let clock = timed(&result).then_some(0.0);
        let runtime = Runtime::mount(result, library, &[], tools.as_mut());
        let motion = animate.then(|| Motion {
            layout: AnimatedLayout::with_spring(motion::ui()),
            reveal: HashMap::new(),
            numbers: HashMap::new(),
            since_edit: 0.0,
        });
        let mut s = Surface {
            library,
            runtime,
            tools,
            width,
            focus: Focus::Idle,
            tabs: HashMap::new(),
            edits: Vec::new(),
            motion,
            issues,
            host: &[],
            quiet: false,
            placed: Placed::new(Node::group(weaver_layout::Style::column(), Vec::new()), width),
            raster: None,
            dirty: true,
            light: 0.0,
            clock,
            sliding: None,
        };
        s.tick_clock();
        s.relayout();
        Ok(s)
    }

    /// A newer parse of the same reply (streaming): keeps focus, tabs, the user's
    /// writes and every spring.
    pub fn update(&mut self, result: ParseResult) {
        self.wake_caret();
        self.issues = issues(&result);
        self.clock = timed(&result).then(|| self.clock.unwrap_or(0.0));
        self.runtime = Runtime::mount(result, self.library, &[], self.tools.as_mut());
        let edits = std::mem::take(&mut self.edits);
        for e in &edits {
            self.apply(e);
        }
        self.edits = edits;
        self.tick_clock();
        self.relayout();
    }

    /// Leave `names` out: the host draws them (the overlay's screen anchors).
    pub fn hosting(&mut self, names: &'static [&'static str]) {
        self.host = names;
        self.relayout();
    }

    /// Draw with the dark (0) or light (1) tokens, or a blend while cross-fading.
    pub fn set_light(&mut self, light: f64) {
        if light != self.light {
            self.light = light;
            self.relayout();
        }
    }

    /// Show nothing that cannot be drawn properly: no `unsupported:` notes,
    /// no parse issues. The reply's own author never sees those anyway.
    pub fn quiet(&mut self) {
        self.quiet = true;
        self.relayout();
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn resize(&mut self, width: f64) {
        if width == self.width {
            return;
        }
        self.width = width;
        self.relayout();
    }

    pub fn runtime(&self) -> &Runtime<'static> {
        &self.runtime
    }

    pub fn focus(&self) -> &Focus {
        &self.focus
    }

    /// Parse problems are drawn as notes (unknown components, bad arguments).
    pub fn has_issues(&self) -> bool {
        !self.issues.is_empty()
    }

    pub fn height(&self) -> f64 {
        self.placed.size.height
    }

    pub fn hits(&self) -> Vec<(Hit, Rect)> {
        self.placed.hits()
    }

    /// Spring state of a streamed number (count-ups, chart values), for tests and hosts.
    pub fn number(&self, key_suffix: &str) -> Option<f64> {
        let m = self.motion.as_ref()?;
        m.numbers.iter().find(|(k, _)| k.ends_with(key_suffix)).map(|(_, a)| a.value())
    }

    fn apply(&mut self, e: &Edit) {
        match e {
            Edit::Field { form, component, name, value } => {
                self.runtime.set_field(form.as_deref(), component, name, value.clone(), self.tools.as_mut())
            }
            Edit::State { name, value } => self.runtime.set(name, value.clone(), self.tools.as_mut()),
        }
    }

    fn write(&mut self, field: &Field, value: Value) {
        let edit = match &field.binding {
            Some(target) => Edit::State { name: target.clone(), value },
            None => Edit::Field { form: field.form.clone(), component: field.component, name: field.name.clone(), value },
        };
        self.apply(&edit);
        self.edits.push(edit);
    }

    fn value(&self, field: &Field) -> Value {
        match (&field.binding, &field.form) {
            (Some(target), _) => self.runtime.get(target),
            (None, Some(form)) => self.runtime.get(form).get(&field.name).and_then(|f| f.get("value")).cloned().unwrap_or(Value::Null),
            (None, None) => self.runtime.get(&field.name).get("value").cloned().unwrap_or(Value::Null),
        }
    }

    /// Colours are written out while building (chart themes, icons), so the
    /// scheme applies here as well as when painting.
    fn relayout(&mut self) {
        crate::theme::with_light(self.light, || self.build());
    }

    fn build(&mut self) {
        let lib = self.library;
        let known = |name: &str| lib.component(name).is_some();
        let unknown: &dyn Fn(&str) -> bool = &|name| self.host.contains(&name) || (self.quiet && !known(name));
        let tree = self.runtime.tree().map(|e| strip(e, unknown));
        let store = |name: &str| self.runtime.get(name);
        let tabs = |key: &str| self.tabs.get(key).cloned();
        let numbers: &dyn Numbers = match &self.motion {
            Some(m) => m,
            None => &Exact,
        };
        let mut b = Builder { store: &store, focus: &self.focus, tabs: &tabs, numbers, targets: Vec::new() };
        let mut kids: Vec<Node> = tree.iter().map(|e| b.element(e, "", self.width, None)).collect();
        if !self.quiet {
            kids.extend(self.issues.iter().map(|i| unsupported(i, self.width).keyed(format!("issue:{i}"))));
        }
        let root = Node::group(weaver_layout::Style::column().width(self.width).gap(crate::theme::SPACE_M), kids);
        let targets = std::mem::take(&mut b.targets);
        self.placed = Placed::new(root, self.width);
        self.dirty = true;
        if let Some(m) = &mut self.motion {
            let keyed = self.placed.keyed();
            for (k, _) in &keyed {
                m.reveal.entry(k.clone()).or_insert_with(|| Animated::new(0.0, 1.0, motion::ui()));
            }
            m.layout.set_targets(keyed);
            for (k, t) in targets {
                m.numbers.entry(k).or_insert_with(|| Animated::new(0.0, t, motion::progress())).set_target(t);
            }
        }
    }

    /// The caret shows solid again: the text or focus just changed.
    fn wake_caret(&mut self) {
        if let Some(m) = &mut self.motion {
            m.since_edit = 0.0;
        }
    }

    /// The reply animates with `$t`, so every frame redraws.
    pub fn animated(&self) -> bool {
        self.clock.is_some()
    }

    /// Jump `$t` to `t` seconds (still renders, restored pins).
    pub fn set_time(&mut self, t: f64) {
        if self.clock.is_some() {
            self.clock = Some(t);
            self.tick_clock();
            self.relayout();
        }
    }

    fn tick_clock(&mut self) {
        if let Some(t) = self.clock {
            self.runtime.set("$t", Value::Num(t), self.tools.as_mut());
        }
    }

    /// Every write the user made, in order: what a pinned widget saves.
    pub fn state(&self) -> Vec<(String, Value)> {
        self.edits
            .iter()
            .filter_map(|e| match e {
                Edit::State { name, value } => Some((name.clone(), value.clone())),
                Edit::Field { .. } => None,
            })
            .collect()
    }

    /// Put back saved `$var` writes (a restored pin).
    pub fn restore(&mut self, state: Vec<(String, Value)>) {
        for (name, value) in state {
            let edit = Edit::State { name, value };
            self.apply(&edit);
            self.edits.push(edit);
        }
        self.relayout();
    }

    /// Steps the springs, the caret blink and `$t`; true while anything still moves.
    pub fn advance(&mut self, dt: f64) -> bool {
        if let Some(t) = &mut self.clock {
            *t += dt;
            self.tick_clock();
            self.relayout();
        }
        let timed = self.clock.is_some();
        let Some(m) = &mut self.motion else { return timed };
        let mut moving = m.layout.advance(dt);
        let before = caret_alpha(m.since_edit);
        m.since_edit += dt;
        let blinking = self.placed.has_caret();
        let blinked = blinking && (caret_alpha(m.since_edit) - before).abs() > 1e-3;
        for a in m.reveal.values_mut() {
            moving |= a.advance(dt);
        }
        let mut counting = false;
        for a in m.numbers.values_mut() {
            counting |= a.advance(dt);
        }
        if counting {
            self.relayout();
        } else if moving || blinked {
            self.dirty = true;
        }
        moving || counting || blinking || timed
    }

    /// Jump every spring to rest.
    pub fn settle(&mut self) {
        if let Some(m) = &mut self.motion {
            m.layout.set_reduced_motion(true);
            m.layout.set_reduced_motion(false);
            m.reveal.values_mut().for_each(Animated::settle);
            m.numbers.values_mut().for_each(Animated::settle);
        }
        self.relayout();
    }

    /// Set a slider from the pointer's x. A slider bound to a plain number
    /// `$var` writes a number; otherwise OpenUI's `[v]`.
    fn slide(&mut self, field: &Field, min: f64, max: f64, step: f64, r: Rect, x: f64) {
        let frac = ((x - r.x - KNOB / 2.0) / (r.width - KNOB)).clamp(0.0, 1.0);
        let raw = min + frac * (max - min);
        let v = if step > 0.0 { (min + ((raw - min) / step).round() * step).min(max) } else { raw };
        let value = match (&field.binding, self.value(field)) {
            (Some(_), Value::Num(_)) => Value::Num(v),
            _ => Value::Arr(vec![Value::Num(v)]),
        };
        if value != self.value(field) {
            self.write(field, value);
            self.relayout();
        }
    }

    /// The pointer moved with the button down: drags a pressed slider.
    /// True when something changed (redraw).
    pub fn drag(&mut self, x: f64, _y: f64) -> bool {
        let Some((field, min, max, step, r)) = self.sliding.clone() else { return false };
        let before = self.edits.len();
        self.slide(&field, min, max, step, r, x);
        self.edits.len() != before
    }

    /// The button went up: a drag ends.
    pub fn release(&mut self) {
        self.sliding = None;
    }

    /// A press at `(x, y)` (surface pixels): returns the conversation events it raised.
    pub fn press(&mut self, x: f64, y: f64) -> Vec<ActionEvent> {
        self.wake_caret();
        self.sliding = None;
        let hit = self.placed.hit_at(x, y).map(|(h, r)| (h.clone(), r));
        self.focus = std::mem::take(&mut self.focus).reduce(&Event::Press(hit.as_ref().map(|(h, _)| h.clone())));
        let mut events = Vec::new();
        match hit {
            Some((Hit::Button { label, action, form }, _)) => {
                events = self.runtime.trigger(&label, form.as_deref(), &action, self.tools.as_mut());
            }
            Some((Hit::Choose { field, value }, _)) => self.write(&field, Value::Str(value)),
            Some((Hit::Toggle { field, .. }, _)) if field.component == "Toggle" => {
                let on = self.value(&field).truthy();
                self.write(&field, Value::Bool(!on));
            }
            Some((Hit::Toggle { field, item }, _)) => {
                let mut map = match self.value(&field) {
                    Value::Obj(m) => m,
                    _ => Vec::new(),
                };
                match map.iter_mut().find(|(k, _)| *k == item) {
                    Some((_, v)) => *v = Value::Bool(!v.truthy()),
                    // Unset items start from defaultChecked, which only the tree knows; the
                    // builder shows it, so flip what is shown.
                    None => map.push((item.clone(), Value::Bool(!self.shown_toggle(&field, &item)))),
                }
                self.write(&field, Value::Obj(map));
            }
            Some((Hit::Slide { field, min, max, step }, r)) => {
                self.slide(&field, min, max, step, r, x);
                self.sliding = Some((field, min, max, step, r));
            }
            Some((Hit::Tab { tabs, value }, _)) => {
                self.tabs.insert(tabs, value);
            }
            Some((Hit::Edit(_) | Hit::OpenSelect(_), _)) | None => {}
        }
        self.relayout();
        events
    }

    fn shown_toggle(&self, field: &Field, item: &str) -> bool {
        fn find(e: &openui_lang::value::Element, field: &Field, item: &str) -> Option<bool> {
            let here = e.type_name == field.component && e.prop("name").and_then(Value::as_str) == Some(field.name.as_str());
            if here {
                if let Some(Value::Arr(items)) = e.prop("items") {
                    for i in items {
                        if let Value::Element(it) = i {
                            if it.prop("name").and_then(Value::as_str) == Some(item) {
                                return Some(it.prop("defaultChecked").is_some_and(Value::truthy));
                            }
                        }
                    }
                }
            }
            e.props.iter().find_map(|(_, v)| find_value(v, field, item))
        }
        fn find_value(v: &Value, field: &Field, item: &str) -> Option<bool> {
            match v {
                Value::Element(e) => find(e, field, item),
                Value::Arr(vs) => vs.iter().find_map(|v| find_value(v, field, item)),
                _ => None,
            }
        }
        self.runtime.tree().and_then(|t| find(&t, field, item)).unwrap_or(false)
    }

    /// A key for the focused field.
    pub fn key(&mut self, key: Key) {
        self.wake_caret();
        if let Focus::Editing { field } = &self.focus {
            let field = field.clone();
            let mut text = match self.value(&field) {
                Value::Null => String::new(),
                v => v.to_js_string(),
            };
            let changed = match key {
                Key::Char(c) => {
                    text.push(c);
                    true
                }
                Key::Enter if field.component == "TextArea" => {
                    text.push('\n');
                    true
                }
                Key::Backspace => text.pop().is_some(),
                Key::Enter | Key::Escape => false,
            };
            if changed {
                self.write(&field, Value::Str(text));
            }
        }
        self.focus = std::mem::take(&mut self.focus).reduce(&Event::Key(key));
        self.relayout();
    }

    /// The current frame, transparent around the components. It is
    /// rasterised again only when layout or a spring changed since the last
    /// call; otherwise this returns the cached pixmap.
    pub fn raster(&mut self) -> Result<&Pixmap, String> {
        let (w, h) = (self.width.ceil().max(1.0) as u32, self.height().ceil().max(1.0) as u32);
        let stale = self.dirty || self.raster.as_ref().is_none_or(|pm| (pm.width(), pm.height()) != (w, h));
        if stale {
            let mut pm = match self.raster.take() {
                Some(mut pm) if (pm.width(), pm.height()) == (w, h) => {
                    pm.fill(tiny_skia::Color::TRANSPARENT);
                    pm
                }
                _ => Pixmap::new(w, h).ok_or("surface has no area")?,
            };
            let motion: &dyn MotionView = match &self.motion {
                Some(m) => m,
                None => &Still,
            };
            let svg = crate::theme::with_light(self.light, || self.placed.svg(motion));
            paint_svg(&svg, &mut pm.as_mut(), Transform::identity())?;
            self.dirty = false;
            self.raster = Some(pm);
        }
        Ok(self.raster.as_ref().expect("rasterised above"))
    }

    /// Composite the current frame into the caller's `target` through
    /// `transform`; see [`Surface::raster`] for when it is redrawn.
    pub fn draw(&mut self, target: &mut PixmapMut<'_>, transform: Transform, opacity: f32) -> Result<(), String> {
        let pm = self.raster()?;
        target.draw_pixmap(0, 0, pm.as_ref(), &PixmapPaint { opacity, ..PixmapPaint::default() }, transform, None);
        Ok(())
    }
}

fn strip(mut e: Element, host: &dyn Fn(&str) -> bool) -> Element {
    for (_, v) in &mut e.props {
        strip_value(v, host);
    }
    e
}

/// Removes every element `host` names (drawn elsewhere, or not drawable).
fn strip_value(v: &mut Value, host: &dyn Fn(&str) -> bool) {
    let hosted = |v: &Value| matches!(v, Value::Element(e) if host(&e.type_name));
    match v {
        Value::Arr(items) => {
            items.retain(|i| !hosted(i));
            items.iter_mut().for_each(|i| strip_value(i, host));
        }
        v if hosted(v) => *v = Value::Null,
        Value::Element(e) => e.props.iter_mut().for_each(|(_, p)| strip_value(p, host)),
        _ => {}
    }
}

/// Rasterise `svg` into `target` through `transform`, with Inter loaded.
pub fn paint_svg(svg: &str, target: &mut PixmapMut<'_>, transform: Transform) -> Result<(), String> {
    let resolvers = usvg::Resolvers { font: fonts()?.resolver(), ..usvg::Resolvers::default() };
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), &resolvers).map_err(|e| format!("openui-native produced invalid SVG: {e}"))?;
    resvg::render(&tree, transform, target);
    Ok(())
}
