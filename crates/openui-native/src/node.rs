//! The drawable tree: boxes, text runs and embedded SVG (charts, icons) with
//! weaver-layout styles. Components ([`crate::build`]) are written in these
//! terms; this module lays them out, finds what is under the pointer and
//! paints them as one SVG document.

use std::fmt::Write as _;

use openui_lang::value::Value;
use weaver_layout::{LayoutTree, NodeId, Rect, Size, Style};

use crate::text::{fonts, FAMILY, TRACKING_EM};
use crate::theme::{Color, Type};

/// A form field the store knows: bound to a `$state` or written under its form.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub form: Option<String>,
    pub name: String,
    pub component: &'static str,
    /// `$name` of a two-way binding, when the `value` prop has one.
    pub binding: Option<String>,
}

/// What a press on a node does.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Button { label: String, action: Value, form: Option<String> },
    /// Focus a text field (Input, TextArea).
    Edit(Field),
    /// Open or close a Select.
    OpenSelect(Field),
    /// Pick a Select option or a radio item.
    Choose { field: Field, value: String },
    /// Flip one checkbox or switch.
    Toggle { field: Field, item: String },
    /// Set a slider from the pointer's x within `track`.
    Slide { field: Field, min: f64, max: f64, step: f64 },
    Tab { tabs: String, value: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Start,
    Middle,
}

/// A text cursor in a [`Look::Text`]: before the first logical character
/// (over a placeholder) or after the last one, in the given colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Caret {
    Start(Color),
    End(Color),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    None,
    Box { fill: Option<Color>, stroke: Option<Color>, radius: f64 },
    /// Lines in logical order; painting reorders them (UAX #9). A line
    /// whose paragraph is right-to-left aligns to the right edge. With
    /// `caret`, a text cursor follows the last line's last character.
    Text { lines: Vec<String>, ty: Type, color: Color, anchor: Anchor, caret: Option<Caret> },
    /// A complete `<svg>` document drawn at the node's origin.
    Svg(String),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub style: Style,
    pub look: Look,
    /// Keyed nodes fade in when they first appear and glide when the layout moves them.
    pub key: Option<String>,
    pub hit: Option<Hit>,
    /// Children paint only inside this node's rectangle (a scrolled field).
    pub clip: bool,
    pub children: Vec<Node>,
}

impl Node {
    pub fn new(style: Style, look: Look) -> Node {
        Node { style, look, key: None, hit: None, clip: false, children: Vec::new() }
    }
    pub fn group(style: Style, children: Vec<Node>) -> Node {
        Node { children, ..Node::new(style, Look::None) }
    }
    pub fn boxed(style: Style, fill: Option<Color>, stroke: Option<Color>, radius: f64, children: Vec<Node>) -> Node {
        Node { children, ..Node::new(style, Look::Box { fill, stroke, radius }) }
    }
    /// Text wrapped to `max` wide; the node is as wide as its longest line.
    pub fn text(s: &str, ty: Type, color: Color, max: f64) -> Node {
        let f = fonts().expect("fonts are checked when a Surface is created");
        let lines = f.wrap(s, ty.0, ty.2, max.max(1.0));
        // Right-to-left text takes the whole width so it can sit on the right.
        let w = if lines.iter().any(|l| crate::text::rtl(l)) {
            max.max(1.0)
        } else {
            lines.iter().map(|l| f.width(l, ty.0, ty.2)).fold(0.0, f64::max).ceil().min(max.max(1.0))
        };
        let h = ty.line() * lines.len() as f64;
        Node::new(Style::new().content(w, h), Look::Text { lines, ty, color, anchor: Anchor::Start, caret: None })
    }
    /// One unwrapped line.
    pub fn label(s: &str, ty: Type, color: Color) -> Node {
        let w = text_width(s, ty).ceil();
        Node::new(Style::new().content(w, ty.line()), Look::Text { lines: vec![s.to_string()], ty, color, anchor: Anchor::Start, caret: None })
    }
    /// Lines already wrapped, filling `w` (a text field's content box),
    /// each aligned by its direction, with an optional caret.
    pub fn lines(lines: Vec<String>, ty: Type, color: Color, w: f64, caret: Option<Caret>) -> Node {
        let h = ty.line() * lines.len().max(1) as f64;
        Node::new(Style::new().size(w, h), Look::Text { lines, ty, color, anchor: Anchor::Start, caret })
    }
    pub fn svg(svg: String, w: f64, h: f64) -> Node {
        Node::new(Style::new().size(w, h), Look::Svg(svg))
    }
    pub fn keyed(mut self, key: impl Into<String>) -> Node {
        self.key = Some(key.into());
        self
    }
    pub fn hit(mut self, hit: Hit) -> Node {
        self.hit = Some(hit);
        self
    }
    pub fn clipped(mut self) -> Node {
        self.clip = true;
        self
    }
}

pub fn text_width(s: &str, ty: Type) -> f64 {
    fonts().expect("fonts are checked when a Surface is created").width(s, ty.0, ty.2)
}

/// `s` wrapped to lines no wider than `max`.
pub fn text_lines(s: &str, ty: Type, max: f64) -> Vec<String> {
    fonts().expect("fonts are checked when a Surface is created").wrap(s, ty.0, ty.2, max.max(1.0))
}

/// A laid-out tree: every node's rectangle in pre-order, relative to the root.
pub struct Placed {
    pub root: Node,
    pub rects: Vec<Rect>,
    pub size: Size,
}

impl Placed {
    pub fn new(root: Node, width: f64) -> Placed {
        let mut tree = LayoutTree::new();
        let mut order = Vec::new();
        let id = insert(&mut tree, &root, &mut order);
        let height = tree.measure(id, Size::new(width, f64::INFINITY)).height;
        let layout = tree.compute(id, Size::new(width, height));
        let rects = order.iter().map(|&n| layout.rect(n)).collect();
        Placed { root, rects, size: Size::new(width, height) }
    }

    /// Every keyed node with its rectangle.
    /// Some text shows a caret, so frames keep coming while it blinks.
    pub fn has_caret(&self) -> bool {
        fn walk(n: &Node) -> bool {
            matches!(n.look, Look::Text { caret: Some(_), .. }) || n.children.iter().any(walk)
        }
        walk(&self.root)
    }

    pub fn keyed(&self) -> Vec<(String, Rect)> {
        let mut out = Vec::new();
        walk(&self.root, &mut 0, &mut |n, i| {
            if let Some(k) = &n.key {
                out.push((k.clone(), self.rects[i]));
            }
        });
        out
    }

    /// The topmost hit region under `(x, y)` and its rectangle.
    pub fn hit_at(&self, x: f64, y: f64) -> Option<(&Hit, Rect)> {
        let mut found = None;
        walk(&self.root, &mut 0, &mut |n, i| {
            let r = self.rects[i];
            if let Some(h) = &n.hit {
                if x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height {
                    found = Some((h, r));
                }
            }
        });
        found
    }

    /// Hit regions in paint order (the overlay makes them pointer-opaque).
    pub fn hits(&self) -> Vec<(Hit, Rect)> {
        let mut out = Vec::new();
        walk(&self.root, &mut 0, &mut |n, i| {
            if let Some(h) = &n.hit {
                out.push((h.clone(), self.rects[i]));
            }
        });
        out
    }

    /// The tree as an SVG document, `motion` placing and fading keyed nodes.
    pub fn svg(&self, motion: &dyn MotionView) -> String {
        let mut s = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">"#,
            w = self.size.width.ceil().max(1.0),
            h = self.size.height.ceil().max(1.0),
        );
        let mut i = 0;
        paint(&self.root, &self.rects, &mut i, (0.0, 0.0), motion, &mut s);
        s.push_str("</svg>");
        s
    }
}

/// Where the springs have keyed nodes right now.
pub trait MotionView {
    /// The animated rectangle, `None` when it rests at its target.
    fn rect(&self, key: &str) -> Option<Rect>;
    /// Reveal progress 0..=1.
    fn reveal(&self, key: &str) -> f64;
    /// Opacity of text carets now (they blink).
    fn caret(&self) -> f64 {
        1.0
    }
}

/// Everything at rest: golden renders and settled frames.
pub struct Still;

impl MotionView for Still {
    fn rect(&self, _: &str) -> Option<Rect> {
        None
    }
    fn reveal(&self, _: &str) -> f64 {
        1.0
    }
}

fn insert(tree: &mut LayoutTree, n: &Node, order: &mut Vec<NodeId>) -> NodeId {
    let me = tree.leaf(n.style);
    order.push(me);
    for c in &n.children {
        let id = insert(tree, c, order);
        tree.add_child(me, id);
    }
    me
}

fn walk<'n>(n: &'n Node, i: &mut usize, f: &mut dyn FnMut(&'n Node, usize)) {
    f(n, *i);
    *i += 1;
    for c in &n.children {
        walk(c, i, f);
    }
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const WRITE: &str = "writing to a String cannot fail";

/// Width of a text caret.
const CARET_W: f64 = 1.5;
/// Room between a caret and the letter it follows.
const CARET_GAP: f64 = 1.0;

/// How far a revealed node rises as it fades in.
const REVEAL_RISE: f64 = 6.0;

fn paint(n: &Node, rects: &[Rect], i: &mut usize, moved: (f64, f64), motion: &dyn MotionView, s: &mut String) {
    let target = rects[*i];
    *i += 1;
    let mut r = target;
    let mut moved_here = moved;
    let mut close = false;
    if let Some(k) = &n.key {
        if let Some(a) = motion.rect(k) {
            r = a;
            moved_here = (a.x - target.x, a.y - target.y);
        }
        let alpha = motion.reveal(k).clamp(0.0, 1.0);
        let (dx, dy) = (moved_here.0 - moved.0, moved_here.1 - moved.1 + (1.0 - alpha) * REVEAL_RISE);
        if alpha < 1.0 || dx != 0.0 || dy != 0.0 {
            write!(s, r#"<g transform="translate({dx:.2},{dy:.2})" opacity="{alpha:.3}">"#).expect(WRITE);
            close = true;
        }
        // Inside the group the parent's offset already applies; draw at the target origin.
        r = Rect::new(target.x, target.y, r.width, r.height);
    }
    match &n.look {
        Look::None => {}
        Look::Box { fill, stroke, radius } => {
            let rad = radius.min(r.width / 2.0).min(r.height / 2.0);
            // Strokes sit inside the box, as CSS borders do.
            let inset = if stroke.is_some() { 0.5 } else { 0.0 };
            write!(
                s,
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{rad:.2}" "#,
                r.x + inset,
                r.y + inset,
                (r.width - 2.0 * inset).max(0.0),
                (r.height - 2.0 * inset).max(0.0),
            )
            .expect(WRITE);
            match fill {
                Some(c) => write!(s, "{}", c.fill_attr()).expect(WRITE),
                None => s.push_str(r#"fill="none""#),
            }
            if let Some(c) = stroke {
                write!(s, r#" {} stroke-width="1""#, c.stroke_attr()).expect(WRITE);
            }
            s.push_str("/>");
        }
        Look::Text { lines, ty, color, anchor, caret } => {
            let f = fonts().expect("fonts are checked when a Surface is created");
            let lh = ty.line();
            let shown: Vec<_> = if lines.is_empty() { vec![String::new()] } else { lines.clone() };
            for (li, text) in shown.iter().enumerate() {
                let line = f.line(text, ty.0, ty.2);
                let left = match anchor {
                    Anchor::Start if line.rtl => r.x + r.width - line.width,
                    Anchor::Start => r.x,
                    Anchor::Middle => r.x + (r.width - line.width) / 2.0,
                };
                // Inter's ascender is 0.96875 em and its content box 1.2109 em; CSS centres that box in the line.
                let top = r.y + li as f64 * lh;
                let base = top + (lh - 1.2109 * ty.0) / 2.0 + 0.96875 * ty.0;
                // One <text> per direction run, placed where UAX #9 puts it;
                // `direction` only makes usvg shape the run's neutrals (end
                // punctuation, mirrored brackets) as the run reads. usvg drops
                // or misplaces spaces at a run's ends, so they are left out
                // and stepped over: a run's logical start is its right side
                // when it reads right to left.
                for run in &line.runs {
                    let body = run.text.trim_matches(' ');
                    if body.is_empty() {
                        continue;
                    }
                    let lead = f.width(&run.text[..run.text.len() - run.text.trim_start_matches(' ').len()], ty.0, ty.2);
                    let dir = if run.rtl { r#" direction="rtl""# } else { "" };
                    let (x, a) = if run.rtl { (left + run.x + run.width - lead, "end") } else { (left + run.x + lead, "start") };
                    write!(
                        s,
                        r#"<text x="{x:.2}" y="{base:.2}" font-family="{FAMILY}" font-size="{}" font-weight="{}" letter-spacing="{:.3}" text-anchor="{a}"{dir} xml:space="preserve" {}>{}</text>"#,
                        ty.0,
                        ty.2.css(),
                        TRACKING_EM * ty.0,
                        color.fill_attr(),
                        esc(body)
                    )
                    .expect(WRITE);
                }
                let at = match caret {
                    Some(Caret::End(c)) if li + 1 == shown.len() => Some((c, line.end, line.end_rtl)),
                    Some(Caret::Start(c)) if li == 0 => Some((c, if line.rtl { line.width } else { 0.0 }, line.rtl)),
                    _ => None,
                };
                if let Some((c, end, end_rtl)) = at {
                    let alpha = motion.caret().clamp(0.0, 1.0);
                    let h = (1.25 * ty.0).min(lh);
                    // After the last letter: on its right, or on its left in right-to-left text; inside the box.
                    let x = if end_rtl { left + end - CARET_W - CARET_GAP } else { left + end + CARET_GAP };
                    let x = x.clamp(r.x, (r.x + r.width - CARET_W).max(r.x));
                    write!(
                        s,
                        r#"<rect x="{x:.2}" y="{:.2}" width="{CARET_W}" height="{h:.2}" {} opacity="{alpha:.3}"/>"#,
                        top + (lh - h) / 2.0,
                        c.fill_attr()
                    )
                    .expect(WRITE);
                }
            }
        }
        Look::Svg(doc) => {
            write!(s, r#"<g transform="translate({:.2},{:.2})">{doc}</g>"#, r.x, r.y).expect(WRITE);
        }
    }
    // Measured advances guess at glyphs Inter lacks (emoji); the clip keeps
    // whatever a fallback font really draws inside the box.
    if n.clip {
        let id = *i - 1;
        write!(
            s,
            r#"<clipPath id="clip{id}"><rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}"/></clipPath><g clip-path="url(#clip{id})">"#,
            r.x, r.y, r.width, r.height
        )
        .expect(WRITE);
    }
    for c in &n.children {
        paint(c, rects, i, moved_here, motion, s);
    }
    if n.clip {
        s.push_str("</g>");
    }
    if close {
        s.push_str("</g>");
    }
}
