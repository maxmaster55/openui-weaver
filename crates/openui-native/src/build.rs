//! OpenUI components as [`Node`]s, sized for a given width. Looks follow
//! react-ui's `components/*/*.scss`; a component without a builder here draws a
//! visible `unsupported: <Name>` note instead of disappearing.

use openui_lang::ast::Expr;
use openui_lang::value::{js_number_string, Element, Value};
use weaver_charts::{Chart, Theme};
use weaver_layout::{Align, Insets, Justify, Style};

use crate::node::{text_lines, text_width, Anchor, Caret, Field, Hit, Look, Node};
use crate::surface::Focus;
use crate::theme::*;

/// Springs behind streamed numbers: what to show now for a value heading to `target`.
pub trait Numbers {
    fn shown(&self, key: &str, target: f64) -> f64;
}

/// Numbers at their targets.
pub struct Exact;

impl Numbers for Exact {
    fn shown(&self, _: &str, target: f64) -> f64 {
        target
    }
}

/// What the builder reads: the state store, interaction state, number springs.
pub struct Builder<'a> {
    pub store: &'a dyn Fn(&str) -> Value,
    pub focus: &'a Focus,
    pub tabs: &'a dyn Fn(&str) -> Option<String>,
    pub numbers: &'a dyn Numbers,
    /// Every number drawn this frame with its target, for the springs.
    pub targets: Vec<(String, f64)>,
}

fn s<'e>(e: &'e Element, k: &str) -> Option<&'e str> {
    match e.prop(k) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

fn n(e: &Element, k: &str) -> Option<f64> {
    match e.prop(k) {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

fn elems(v: Option<&Value>) -> Vec<&Element> {
    match v {
        Some(Value::Element(e)) => vec![e],
        Some(Value::Arr(items)) => items.iter().flat_map(|i| elems(Some(i))).collect(),
        _ => Vec::new(),
    }
}

fn nums(v: Option<&Value>) -> Vec<f64> {
    match v {
        Some(Value::Arr(items)) => items.iter().map(|i| if let Value::Num(n) = i { *n } else { 0.0 }).collect(),
        _ => Vec::new(),
    }
}

fn strs(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Arr(items)) => items.iter().map(Value::to_js_string).collect(),
        _ => Vec::new(),
    }
}

fn pad(v: f64, h: f64) -> Insets {
    Insets { top: v, right: h, bottom: v, left: h }
}

pub fn icon_svg(name: &str, size: f64, color: Color) -> Option<String> {
    weaver_icons::get(name).map(|i| i.svg().size(size).color(color.css()).to_string())
}

fn icon(name: &str, size: f64, color: Color) -> Node {
    let svg = icon_svg(name, size, color).unwrap_or_else(|| panic!("weaver-icons has no `{name}` icon"));
    Node::svg(svg, size, size)
}

pub fn unsupported(what: &str, w: f64) -> Node {
    Node::boxed(
        Style::column().padding(pad(SPACE_S, SPACE_M)).align_self(Align::Start),
        Some(DANGER.alpha(0.1)),
        Some(DANGER.alpha(0.5)),
        RADIUS_M,
        vec![Node::text(&format!("unsupported: {what}"), LABEL_SM, TEXT_DANGER, w - 2.0 * SPACE_M)],
    )
}

/// Lays `items` (already sized) into rows no wider than `w`.
fn wrap_rows(items: Vec<Node>, w: f64, gap: f64) -> Node {
    let mut rows: Vec<Vec<Node>> = vec![Vec::new()];
    let mut used = 0.0;
    for item in items {
        let iw = item_width(&item);
        let row = rows.last_mut().expect("starts with one row");
        if !row.is_empty() && used + gap + iw > w {
            rows.push(Vec::new());
            used = 0.0;
        }
        let row = rows.last_mut().expect("just pushed");
        used += if row.is_empty() { iw } else { gap + iw };
        row.push(item);
    }
    let rows = rows
        .into_iter()
        .map(|mut r| {
            r.iter_mut().for_each(|k| k.style = k.style.align_self(Align::Center));
            Node::group(Style::row().gap(gap).align(Align::Center), r)
        })
        .collect();
    Node::group(Style::column().gap(gap).align(Align::Start), rows)
}

fn item_width(n: &Node) -> f64 {
    let mut tree = weaver_layout::LayoutTree::new();
    fn ins(t: &mut weaver_layout::LayoutTree, n: &Node) -> weaver_layout::NodeId {
        let id = t.leaf(n.style);
        for c in &n.children {
            let c = ins(t, c);
            t.add_child(id, c);
        }
        id
    }
    let id = ins(&mut tree, n);
    tree.measure(id, weaver_layout::Size::new(f64::INFINITY, f64::INFINITY)).width
}

/// `value` shown with the decimals of `like`.
fn number_text(value: f64, like: f64) -> String {
    let t = js_number_string(like);
    let decimals = t.split_once('.').map_or(0, |(_, d)| d.len());
    format!("{value:.decimals$}")
}

impl Builder<'_> {
    fn shown(&mut self, key: String, target: f64) -> f64 {
        let v = self.numbers.shown(&key, target);
        self.targets.push((key, target));
        v
    }

    /// Children of a container: elements, with bare strings as paragraphs.
    fn children(&mut self, v: Option<&Value>, key: &str, w: f64, form: Option<&str>) -> Vec<Node> {
        let items: Vec<&Value> = match v {
            Some(Value::Arr(items)) => items.iter().collect(),
            Some(other) => vec![other],
            None => Vec::new(),
        };
        let mut out = Vec::new();
        for (i, item) in items.into_iter().enumerate() {
            match item {
                Value::Element(e) => out.push(self.element(e, &format!("{key}/{i}"), w, form)),
                Value::Str(t) => out.push(Node::text(t, BODY, TEXT, w).keyed(format!("{key}/{i}"))),
                Value::Arr(_) => out.extend(self.children(Some(item), &format!("{key}/{i}"), w, form)),
                _ => {}
            }
        }
        out
    }

    pub fn element(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        let key = format!("{key}:{}", e.type_name);
        let node = match e.type_name.as_str() {
            "Card" => self.card(e, &key, w, form),
            "CardHeader" => card_header(e, w),
            "TextContent" => text_content(e, w),
            "Callout" => callout(e, w),
            "Steps" => steps(e, w),
            "Buttons" => self.buttons(e, w, form),
            "Button" => button(e, form),
            "Stack" => self.stack(e, &key, w, form),
            "Table" => self.table(e, &key, w, form),
            "Tabs" => self.tabs(e, &key, w, form),
            "Form" => self.form(e, &key, w),
            "FormControl" => self.form_control(e, &key, w, form),
            "Input" | "TextArea" | "Select" | "CheckBoxGroup" | "RadioGroup" | "SwitchGroup" | "Slider" | "Toggle" => {
                self.field(e, &key, w, form)
            }
            "Canvas" => {
                let (svg, h) = crate::canvas::draw(e, w);
                Node::svg(svg, w, h)
            }
            "BarChart" | "LineChart" | "AreaChart" | "PieChart" | "RadialChart" => self.chart(e, &key, w),
            "HorizontalBarChart" => self.hbars(e, &key, w),
            "SingleStackedBarChart" => self.stacked_bar(e, &key, w),
            "MarkDownRenderer" => markdown(e, w),
            "ImageBlock" => image(e, w),
            "ImageGallery" => gallery(e, w),
            "ImageText" | "ImageTextLarge" => image_text(e, w),
            "Chips" => chips(e, w),
            "OptionCards" => option_cards(e, w),
            "TextCallout" => text_callout(e, w),
            "CodeBlock" => code_block(e, w),
            "InlineHeader" => inline_header(e, w),
            "Label" => Node::text(s(e, "text").unwrap_or(""), LABEL_SM_HEAVY, TEXT, w),
            "Accordion" => self.accordion(e, &key, w, form),
            "ListBlock" => list_block(e, w),
            "IconButton" => icon_button(e, form),
            "Text" | "BoldText" => value_text(e, w),
            "IconText" => icon_text(e, w),
            "MetricIndicatorInline" | "MetricIndicatorWithStrikethrough" => metric(e, w),
            "Image" => image(e, w),
            "Separator" => separator(e, w),
            "Tag" => tag(e),
            "TagBlock" => wrap_rows(elems(e.prop("tags")).into_iter().map(tag).collect(), w, SPACE_XS),
            "Icon" => match icon_svg(s(e, "name").unwrap_or(""), n(e, "size").unwrap_or(16.0), TEXT) {
                Some(svg) => {
                    let size = n(e, "size").unwrap_or(16.0);
                    Node::svg(svg, size, size)
                }
                None => unsupported(&format!("Icon {:?}", s(e, "name").unwrap_or("")), w),
            },
            other => unsupported(other, w),
        };
        node.keyed(key)
    }

    /// A surface around its children, laid out like a Stack (react-ui's
    /// Card takes the same direction/gap/align/justify/wrap props).
    fn card(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        let (fill, stroke, p) = match s(e, "variant") {
            Some("sunk") => (Some(SUNK), None, SPACE_L),
            Some("clear") => (None, None, 0.0),
            _ => (Some(SURFACE), Some(BORDER), SPACE_L),
        };
        let inner = self.flex(e, key, w - 2.0 * p, form);
        Node::boxed(Style::column().width(w).padding(p), fill, stroke, RADIUS_3XL, vec![inner])
    }

    fn buttons(&mut self, e: &Element, w: f64, form: Option<&str>) -> Node {
        let items: Vec<Node> = elems(e.prop("buttons")).into_iter().map(|b| button(b, form)).collect();
        match s(e, "direction") {
            Some("column") => Node::group(Style::column().gap(SPACE_S).align(Align::Start), items),
            _ => wrap_rows(items, w, SPACE_S),
        }
    }

    fn stack(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        self.flex(e, key, w, form)
    }

    /// Children laid out by the flex props (direction, gap, align, justify, wrap).
    fn flex(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        let gap = match s(e, "gap") {
            Some("none") => 0.0,
            Some("xs") => SPACE_2XS,
            Some("s") => SPACE_S,
            Some("l") => SPACE_L,
            Some("xl") => SPACE_XL,
            Some("2xl") => SPACE_2XL,
            _ => SPACE_M,
        };
        let align = match s(e, "align") {
            Some("start") | Some("baseline") => Align::Start,
            Some("center") => Align::Center,
            Some("end") => Align::End,
            _ => Align::Stretch,
        };
        let justify = match s(e, "justify") {
            Some("center") => Justify::Center,
            Some("end") => Justify::End,
            Some("between") => Justify::SpaceBetween,
            Some("around") => Justify::SpaceAround,
            Some("evenly") => Justify::SpaceEvenly,
            _ => Justify::Start,
        };
        if s(e, "direction") != Some("row") {
            let mut kids = self.children(e.prop("children"), key, w, form);
            if align != Align::Stretch {
                kids.iter_mut().for_each(|k| k.style = k.style.align_self(align));
            }
            return Node::group(Style::column().width(w).gap(gap).align(align).justify(justify), kids);
        }
        let count = match e.prop("children") {
            Some(Value::Arr(items)) => items.len().max(1),
            _ => 1,
        };
        if e.prop("wrap") == Some(&Value::Bool(true)) {
            let kids = self.children(e.prop("children"), key, w, form);
            return wrap_rows(kids, w, gap);
        }
        let share = (w - gap * (count as f64 - 1.0)) / count as f64;
        let kids = self.children(e.prop("children"), key, share, form);
        let align = if align == Align::Stretch { Align::Start } else { align };
        Node::group(Style::row().width(w).gap(gap).align(align).justify(justify), kids)
    }

    /// Collapsible sections; one is open at a time (the first until another is
    /// pressed), sharing the Tabs selection state.
    fn accordion(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        let items = elems(e.prop("items"));
        let first = items.first().and_then(|i| s(i, "value")).unwrap_or("").to_string();
        let open = (self.tabs)(key).unwrap_or(first);
        let mut rows = Vec::new();
        for (i, it) in items.iter().enumerate() {
            let value = s(it, "value").unwrap_or("");
            let on = value == open;
            if i > 0 {
                rows.push(Node::boxed(Style::new().size(w, 1.0), Some(BORDER), None, 0.0, Vec::new()));
            }
            let head = Node::group(
                Style::row().width(w).padding(pad(SPACE_M, 0.0)).align(Align::Center).justify(Justify::SpaceBetween),
                vec![
                    Node::text(s(it, "trigger").unwrap_or(value), BODY_SM_HEAVY, TEXT, w - 24.0),
                    icon(if on { "chevron-up" } else { "chevron-down" }, 16.0, TEXT_SECONDARY),
                ],
            )
            .hit(Hit::Tab { tabs: key.to_string(), value: value.to_string() });
            rows.push(head);
            if on {
                let k = format!("{key}/{value}");
                let content = self.children(it.prop("content"), &k, w, form);
                rows.push(Node::group(Style::column().width(w).gap(SPACE_M).padding(Insets { top: 0.0, right: 0.0, bottom: SPACE_M, left: 0.0 }), content).keyed(k));
            }
        }
        Node::group(Style::column().width(w), rows)
    }

    /// Bars growing rightwards: a label above each category's bars.
    fn hbars(&mut self, e: &Element, key: &str, w: f64) -> Node {
        let labels = strs(e.prop("labels"));
        let series = elems(e.prop("series"));
        let stacked = s(e, "variant") == Some("stacked");
        let values: Vec<Vec<f64>> = series
            .iter()
            .enumerate()
            .map(|(si, sr)| nums(sr.prop("values")).into_iter().enumerate().map(|(i, v)| self.shown(format!("{key}/{si}/{i}"), v)).collect())
            .collect();
        let at = |si: usize, i: usize| values.get(si).and_then(|v| v.get(i)).copied().unwrap_or(0.0).max(0.0);
        let max = (0..labels.len())
            .map(|i| if stacked { (0..series.len()).map(|si| at(si, i)).sum() } else { (0..series.len()).map(|si| at(si, i)).fold(0.0, f64::max) })
            .fold(0.0, f64::max)
            .max(f64::MIN_POSITIVE);
        let track = w - 56.0;
        let bar = |v: f64, c: Color| Node::boxed(Style::new().size((v / max * track).max(2.0), 12.0), Some(c), None, RADIUS_S, Vec::new());
        let mut rows = Vec::new();
        for (i, label) in labels.iter().enumerate() {
            let mut kids = vec![Node::text(label, LABEL_XS, TEXT_SECONDARY, w)];
            if stacked {
                let segs = (0..series.len()).map(|si| bar(at(si, i), CHART[si % CHART.len()])).collect();
                let total: f64 = (0..series.len()).map(|si| at(si, i)).sum();
                kids.push(Node::group(Style::row().align(Align::Center).gap(SPACE_S), vec![
                    Node::group(Style::row(), segs),
                    Node::label(&js_number_string(total), LABEL_XS, TEXT),
                ]));
            } else {
                for si in 0..series.len() {
                    kids.push(Node::group(Style::row().align(Align::Center).gap(SPACE_S), vec![
                        bar(at(si, i), CHART[si % CHART.len()]),
                        Node::label(&js_number_string(at(si, i)), LABEL_XS, TEXT),
                    ]));
                }
            }
            rows.push(Node::group(Style::column().gap(SPACE_2XS), kids));
        }
        if series.len() > 1 {
            let names: Vec<(String, Color)> = series.iter().enumerate().map(|(si, sr)| (s(sr, "category").unwrap_or("").to_string(), CHART[si % CHART.len()])).collect();
            rows.push(legend(&names, w));
        }
        Node::group(Style::column().width(w).gap(SPACE_M), rows)
    }

    /// One bar split into parts, with a legend.
    fn stacked_bar(&mut self, e: &Element, key: &str, w: f64) -> Node {
        let labels = strs(e.prop("labels"));
        let values: Vec<f64> = nums(e.prop("values")).into_iter().enumerate().map(|(i, v)| self.shown(format!("{key}/{i}"), v).max(0.0)).collect();
        let total: f64 = values.iter().sum::<f64>().max(f64::MIN_POSITIVE);
        let gaps = SPACE_3XS * (values.len().saturating_sub(1)) as f64;
        let segs = values
            .iter()
            .enumerate()
            .map(|(i, v)| Node::boxed(Style::new().size(v / total * (w - gaps), 16.0), Some(CHART[i % CHART.len()]), None, RADIUS_S, Vec::new()))
            .collect();
        let names: Vec<(String, Color)> = labels
            .iter()
            .zip(&values)
            .enumerate()
            .map(|(i, (l, v))| (format!("{l} {}", js_number_string(*v)), CHART[i % CHART.len()]))
            .collect();
        Node::group(Style::column().width(w).gap(SPACE_S), vec![Node::group(Style::row().gap(SPACE_3XS), segs), legend(&names, w)])
    }

    fn table(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        let cols = elems(e.prop("columns"));
        if cols.is_empty() {
            return Node::group(Style::column(), Vec::new());
        }
        let cells: Vec<Vec<Value>> = cols
            .iter()
            .map(|c| match c.prop("data") {
                Some(Value::Arr(v)) => v.clone(),
                _ => Vec::new(),
            })
            .collect();
        let rows = cells.iter().map(Vec::len).max().unwrap_or(0);
        let natural: Vec<f64> = cols
            .iter()
            .zip(&cells)
            .map(|(c, data)| {
                let head = text_width(s(c, "label").unwrap_or(""), LABEL_SM_HEAVY);
                data.iter().map(|v| text_width(&v.to_js_string(), LABEL_SM)).fold(head, f64::max) + 2.0 * SPACE_M
            })
            .collect();
        let total: f64 = natural.iter().sum();
        let widths: Vec<f64> = if total <= w {
            let extra = (w - total) / natural.len() as f64;
            natural.iter().map(|n| n + extra).collect()
        } else {
            natural.iter().map(|n| n * w / total).collect()
        };
        let cell = |content: Node, cw: f64| Node::group(Style::column().width(cw).padding(pad(SPACE_S, SPACE_M)), vec![content]);
        let head: Vec<Node> = cols
            .iter()
            .zip(&widths)
            .map(|(c, &cw)| cell(Node::text(s(c, "label").unwrap_or(""), LABEL_SM_HEAVY, TEXT_SECONDARY, cw - 2.0 * SPACE_M), cw))
            .collect();
        let mut lines = vec![Node::boxed(Style::row().width(w), Some(SUNK), None, 0.0, head)];
        for r in 0..rows {
            lines.push(Node::boxed(Style::new().size(w, 1.0), Some(BORDER), None, 0.0, Vec::new()));
            let row: Vec<Node> = cols
                .iter()
                .zip(&cells)
                .zip(&widths)
                .enumerate()
                .map(|(ci, ((_, data), &cw))| {
                    let inner = cw - 2.0 * SPACE_M;
                    let content = match data.get(r) {
                        Some(Value::Num(v)) => {
                            let shown = self.shown(format!("{key}/{r}/{ci}"), *v);
                            Node::text(&number_text(shown, *v), LABEL_SM, TEXT, inner)
                        }
                        Some(Value::Element(el)) => self.element(el, &format!("{key}/{r}/{ci}"), inner, form),
                        Some(v) if !v.is_null() => Node::text(&v.to_js_string(), LABEL_SM, TEXT, inner),
                        _ => Node::label("", LABEL_SM, TEXT),
                    };
                    cell(content, cw)
                })
                .collect();
            lines.push(Node::group(Style::row().width(w), row).keyed(format!("{key}/row{r}")));
        }
        Node::boxed(Style::column().width(w), None, Some(BORDER), RADIUS_L, lines)
    }

    fn tabs(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        let items = elems(e.prop("items"));
        let Some(first) = items.first() else {
            return Node::group(Style::column(), Vec::new());
        };
        let selected = (self.tabs)(key).unwrap_or_else(|| s(first, "value").unwrap_or("").to_string());
        let triggers: Vec<Node> = items
            .iter()
            .map(|t| {
                let value = s(t, "value").unwrap_or("");
                let on = value == selected;
                let (fill, color) = if on { (Some(ELEVATED), TEXT) } else { (None, TEXT_SECONDARY) };
                Node::boxed(
                    Style::row().padding(pad(SPACE_XS, SPACE_M)),
                    fill,
                    None,
                    RADIUS_M,
                    vec![Node::label(s(t, "trigger").unwrap_or(value), LABEL_SM_HEAVY, color)],
                )
                .hit(Hit::Tab { tabs: key.to_string(), value: value.to_string() })
            })
            .collect();
        let bar = Node::boxed(
            Style::row().padding(SPACE_2XS).gap(SPACE_2XS).align_self(Align::Start),
            Some(SUNK),
            None,
            RADIUS_L,
            triggers,
        );
        let mut kids = vec![bar];
        if let Some(t) = items.iter().find(|t| s(t, "value") == Some(selected.as_str())) {
            let content = self.children(t.prop("content"), &format!("{key}/{selected}"), w, form);
            kids.push(Node::group(Style::column().width(w).gap(SPACE_M), content).keyed(format!("{key}/{selected}")));
        }
        Node::group(Style::column().width(w).gap(SPACE_M), kids)
    }

    fn form(&mut self, e: &Element, key: &str, w: f64) -> Node {
        let name = s(e, "name").unwrap_or("");
        let mut kids = self.children(e.prop("fields"), &format!("{key}/f"), w, Some(name));
        if let Some(Value::Element(b)) = e.prop("buttons") {
            kids.push(self.element(b, &format!("{key}/b"), w, Some(name)));
        }
        Node::group(Style::column().width(w).gap(SPACE_L), kids)
    }

    fn form_control(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        let mut kids = vec![Node::text(s(e, "label").unwrap_or(""), LABEL_SM_HEAVY, TEXT, w)];
        if let Some(Value::Element(input)) = e.prop("input") {
            kids.push(self.element(input, key, w, form));
        }
        if let Some(hint) = s(e, "hint") {
            kids.push(Node::text(hint, LABEL_XS, TEXT_SECONDARY, w));
        }
        Node::group(Style::column().width(w).gap(SPACE_XS), kids)
    }

    /// The field's store identity and current value (bound state, the value written
    /// under its form, or its literal/default).
    fn field_value(&self, e: &Element, form: Option<&str>) -> Result<(Field, Value), String> {
        let name = s(e, "name").unwrap_or("").to_string();
        let component = crate::library::component(&e.type_name).expect("dispatched on a known field").name;
        let binding = match e.prop("value") {
            Some(Value::Binding(b)) if b.expr == Expr::State("$value".into()) => Some(b.target.clone()),
            Some(Value::Binding(b)) => return Err(format!("{} with a computed binding on {}", e.type_name, b.target)),
            _ => None,
        };
        let field = Field { form: form.map(str::to_string), name: name.clone(), component, binding };
        let stored = match (&field.binding, form) {
            (Some(target), _) => (self.store)(target),
            (None, Some(form)) => (self.store)(form).get(&name).and_then(|f| f.get("value")).cloned().unwrap_or(Value::Null),
            (None, None) => (self.store)(&name).get("value").cloned().unwrap_or(Value::Null),
        };
        let value = match (stored, e.prop("value")) {
            (Value::Null, Some(v)) if !matches!(v, Value::Binding(_)) => v.clone(),
            (Value::Null, _) => match e.type_name.as_str() {
                "RadioGroup" => e.prop("defaultValue").cloned().unwrap_or(Value::Null),
                "Slider" => e.prop("defaultValue").cloned().unwrap_or(Value::Arr(vec![Value::Num(n(e, "min").unwrap_or(0.0))])),
                "Toggle" => Value::Bool(false),
                _ => Value::Null,
            },
            (v, _) => v,
        };
        Ok((field, value))
    }

    fn field(&mut self, e: &Element, key: &str, w: f64, form: Option<&str>) -> Node {
        let (field, value) = match self.field_value(e, form) {
            Ok(fv) => fv,
            Err(what) => return unsupported(&what, w),
        };
        let editing = matches!(self.focus, Focus::Editing { field: f } if *f == field);
        match e.type_name.as_str() {
            "Input" => text_field(e, field, &value, editing, w, 1),
            "TextArea" => text_field(e, field, &value, editing, w, n(e, "rows").unwrap_or(3.0).max(1.0) as usize),
            "Select" => {
                let open = matches!(self.focus, Focus::Choosing { field: f } if *f == field);
                select(e, &field, &value, open, w)
            }
            "CheckBoxGroup" | "SwitchGroup" => toggles(e, &field, &value, key, w),
            "RadioGroup" => radios(e, &field, &value, w),
            "Slider" => slider(e, field, &value, key, w),
            "Toggle" => toggle(e, field, value.truthy(), key, w),
            other => unreachable!("{other} is not a field"),
        }
    }

    fn chart(&mut self, e: &Element, key: &str, w: f64) -> Node {
        let labels = strs(e.prop("labels"));
        let theme = Theme {
            background: None,
            grid: BORDER.css(),
            axis: BORDER_INTERACTIVE.css(),
            label: TEXT_SECONDARY.css(),
            track: ELEVATED.css(),
            value: TEXT.css(),
            series: CHART.iter().map(|c| c.css()).collect(),
            font: crate::text::FAMILY.to_string(),
        };
        let (chart, h) = if e.type_name == "PieChart" || e.type_name == "RadialChart" {
            let h = w.min(220.0);
            let mut chart = Chart::donut().size(w, h);
            for (i, (label, v)) in labels.iter().zip(nums(e.prop("values"))).enumerate() {
                chart = chart.slice(label.clone(), self.shown(format!("{key}/{i}"), v));
            }
            (chart, h)
        } else {
            let h = n(e, "height").unwrap_or(200.0);
            let mut chart = match e.type_name.as_str() {
                "BarChart" => Chart::bar().stacked(s(e, "variant") == Some("stacked")),
                "AreaChart" => Chart::area().smooth(s(e, "variant") == Some("natural")),
                _ => Chart::line().smooth(s(e, "variant") == Some("natural")),
            }
            .size(w, h)
            .labels(labels);
            let series = elems(e.prop("series"));
            for (si, sr) in series.iter().enumerate() {
                let values: Vec<f64> = nums(sr.prop("values"))
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| self.shown(format!("{key}/{si}/{i}"), v))
                    .collect();
                chart = chart.series(s(sr, "category").unwrap_or("").to_string(), values);
            }
            (chart.legend(series.len() > 1), h)
        };
        let mut kids = vec![Node::svg(chart.to_svg_with(&theme), w, h)];
        let axes: Vec<&str> = [s(e, "xLabel"), s(e, "yLabel")].into_iter().flatten().collect();
        if !axes.is_empty() {
            kids.push(Node::text(&axes.join(" · "), LABEL_XS, TEXT_SECONDARY, w));
        }
        Node::group(Style::column().width(w).gap(SPACE_XS), kids)
    }
}

fn card_header(e: &Element, w: f64) -> Node {
    let mut kids = Vec::new();
    if let Some(t) = s(e, "title") {
        kids.push(Node::text(t, HEADING_SM, TEXT, w));
    }
    if let Some(t) = s(e, "subtitle") {
        kids.push(Node::text(t, BODY_SM, TEXT_SECONDARY, w));
    }
    Node::group(Style::column().gap(SPACE_3XS), kids)
}

fn text_content(e: &Element, w: f64) -> Node {
    let ty = match s(e, "size") {
        Some("small") => BODY_SM,
        Some("small-heavy") => BODY_SM_HEAVY,
        Some("large") => BODY_LG,
        Some("large-heavy") => BODY_LG_HEAVY,
        _ => BODY,
    };
    Node::text(s(e, "text").unwrap_or(""), ty, TEXT, w)
}

fn callout(e: &Element, w: f64) -> Node {
    let (fill, stroke, ink, glyph) = match s(e, "variant") {
        Some("warning") => (ALERT.alpha(0.1), ALERT.alpha(0.25), TEXT_ALERT, "triangle-alert"),
        Some("error") => (DANGER.alpha(0.1), DANGER.alpha(0.25), TEXT_DANGER, "circle-x"),
        Some("success") => (SUCCESS.alpha(0.1), SUCCESS.alpha(0.25), TEXT_SUCCESS, "circle-check"),
        Some("neutral") => (SUNK, BORDER, TEXT, "info"),
        _ => (ACCENT.alpha(0.1), ACCENT.alpha(0.25), TEXT_INFO, "info"),
    };
    let inner = w - 2.0 * SPACE_M - 16.0 - SPACE_S;
    let mut words = Vec::new();
    if let Some(t) = s(e, "title") {
        words.push(Node::text(t, LABEL_SM_HEAVY, ink, inner));
    }
    if let Some(t) = s(e, "description") {
        words.push(Node::text(t, BODY_SM, TEXT_SECONDARY, inner));
    }
    let glyph = Node::group(Style::row().height(LABEL_SM.line()).align(Align::Center), vec![icon(glyph, 16.0, ink)]);
    Node::boxed(
        Style::row().width(w).padding(SPACE_M).gap(SPACE_S).align(Align::Start),
        Some(fill),
        Some(stroke),
        RADIUS_L,
        vec![glyph, Node::group(Style::column().gap(SPACE_3XS), words)],
    )
}

fn steps(e: &Element, w: f64) -> Node {
    let inner = w - 24.0 - SPACE_M;
    let items = elems(e.prop("items"))
        .into_iter()
        .enumerate()
        .map(|(i, it)| {
            let mut number = Node::label(&(i + 1).to_string(), LABEL_XS, TEXT);
            if let Look::Text { anchor, .. } = &mut number.look {
                *anchor = Anchor::Middle;
            }
            let badge = Node::boxed(Style::row().size(24.0, 24.0).center(), Some(ELEVATED), None, RADIUS_FULL, vec![number]);
            let mut words = Vec::new();
            if let Some(t) = s(it, "title") {
                words.push(Node::text(t, BODY_SM_HEAVY, TEXT, inner));
            }
            if let Some(t) = s(it, "details") {
                words.push(Node::text(t, BODY_SM, TEXT_SECONDARY, inner));
            }
            Node::group(Style::row().gap(SPACE_M).align(Align::Start), vec![badge, Node::group(Style::column(), words)])
        })
        .collect();
    Node::group(Style::column().gap(SPACE_M), items)
}

fn button(b: &Element, form: Option<&str>) -> Node {
    let label = s(b, "label").unwrap_or("");
    let destructive = s(b, "type") == Some("destructive");
    let (h, px) = match s(b, "size") {
        Some("extra-small") => (24.0, SPACE_S),
        Some("small") => (32.0, SPACE_M),
        Some("large") => (40.0, SPACE_L),
        _ => (36.0, SPACE_M),
    };
    let (fill, stroke, ink) = match (s(b, "variant"), destructive) {
        (Some("secondary"), false) => (Some(ELEVATED), Some(BORDER_INTERACTIVE), TEXT),
        (Some("secondary"), true) => (Some(ELEVATED), Some(BORDER_INTERACTIVE), TEXT_DANGER),
        (Some("tertiary"), false) => (None, None, TEXT),
        (Some("tertiary"), true) => (None, None, TEXT_DANGER),
        (_, false) => (Some(ACCENT), None, ON_ACCENT),
        (_, true) => (Some(DANGER), None, ON_ACCENT),
    };
    let text = Node::label(label, LABEL_SM_HEAVY, ink);
    let w = text_width(label, LABEL_SM_HEAVY).ceil() + 2.0 * px;
    Node::boxed(Style::row().size(w, h).center().align_self(Align::Start), fill, stroke, RADIUS_M, vec![text]).hit(Hit::Button {
        label: label.to_string(),
        action: b.prop("action").cloned().unwrap_or(Value::Null),
        form: form.map(str::to_string),
    })
}

fn field_box(w: f64, h: f64, focused: bool, kids: Vec<Node>, style: Style) -> Node {
    // Focus shows as the blinking caret and a slightly stronger neutral
    // border: no accent ring.
    let stroke = if focused { BORDER_FOCUSED } else { BORDER_INTERACTIVE };
    Node::boxed(style.size(w, h).padding(pad(0.0, SPACE_M)), Some(SUNK), Some(stroke), RADIUS_M, kids).clipped()
}

/// A host that keeps the keyboard itself (the overlay's prompt) ends a field's
/// value with this to show its caret. Inter has no such glyph, and a fallback
/// font would draw that whole line wider than it was measured, so the field
/// draws its own caret instead.
const HOST_CARET: char = '▏';

/// Lines an Input grows to before it scrolls.
const INPUT_MAX_LINES: usize = 4;

fn text_field(e: &Element, field: Field, value: &Value, editing: bool, w: f64, rows: usize) -> Node {
    let inner = w - 2.0 * SPACE_M;
    let mut raw = if value.is_null() { String::new() } else { value.to_js_string() };
    let editing = editing || raw.ends_with(HOST_CARET);
    if raw.ends_with(HOST_CARET) {
        raw.pop();
    }
    let shown = if s(e, "type") == Some("password") { "•".repeat(raw.chars().count()) } else { raw };
    // Typing happens at the end of the value; over a placeholder the caret
    // waits where the first letter will go.
    let (text, color, caret) = if shown.is_empty() {
        (s(e, "placeholder").unwrap_or("").to_string(), TEXT_DISABLED, editing.then_some(Caret::Start(TEXT)))
    } else {
        (shown, TEXT, editing.then_some(Caret::End(TEXT)))
    };
    let ty = if rows == 1 { LABEL_SM } else { BODY_SM };
    // Leave room for the caret after the last line.
    let mut lines = text_lines(&text, ty, inner - 4.0);
    if rows == 1 && lines.len() <= 1 {
        let line = Node::lines(lines, ty, color, inner, caret);
        return field_box(w, 40.0, editing, vec![line], Style::row().align(Align::Center)).hit(Hit::Edit(field));
    }
    // An Input grows to a few lines, a TextArea keeps its rows; past that the
    // field scrolls to the end, where typing happens.
    let shown_rows = if rows == 1 { lines.len().min(INPUT_MAX_LINES) } else { rows };
    let hidden = lines.len().saturating_sub(shown_rows);
    if rows == 1 || editing {
        lines.drain(..hidden);
    } else {
        lines.truncate(shown_rows);
    }
    let kids = vec![Node::lines(lines, ty, color, inner, caret)];
    let (h, style) = if rows == 1 {
        (40.0 + (shown_rows - 1) as f64 * ty.line(), Style::column().justify(Justify::Center))
    } else {
        (rows as f64 * ty.line() + 2.0 * SPACE_S, Style::column().padding(pad(SPACE_S, SPACE_M)))
    };
    field_box(w, h, editing, kids, style).hit(Hit::Edit(field))
}

fn select(e: &Element, field: &Field, value: &Value, open: bool, w: f64) -> Node {
    let items = elems(e.prop("items"));
    let current = value.as_str().unwrap_or("");
    let label = items.iter().find(|i| s(i, "value") == Some(current)).and_then(|i| s(i, "label"));
    let (text, color) = match label {
        Some(l) => (l, TEXT),
        None => (s(e, "placeholder").unwrap_or("Select"), TEXT_DISABLED),
    };
    let trigger = field_box(
        w,
        40.0,
        open,
        vec![Node::label(text, LABEL_SM, color), icon("chevron-down", 16.0, TEXT_SECONDARY)],
        Style::row().align(Align::Center).justify(Justify::SpaceBetween),
    )
    .hit(Hit::OpenSelect(field.clone()));
    if !open {
        return trigger;
    }
    let options = items
        .iter()
        .map(|i| {
            let v = s(i, "value").unwrap_or("");
            let on = v == current;
            let mut row = vec![Node::label(s(i, "label").unwrap_or(v), LABEL_SM, TEXT)];
            if on {
                row.push(icon("check", 16.0, TEXT));
            }
            Node::boxed(
                Style::row().size(w - 2.0 * SPACE_2XS, 32.0).padding(pad(0.0, SPACE_S)).align(Align::Center).justify(Justify::SpaceBetween),
                on.then_some(ELEVATED),
                None,
                RADIUS_S,
                row,
            )
            .hit(Hit::Choose { field: field.clone(), value: v.to_string() })
        })
        .collect();
    let list = Node::boxed(Style::column().width(w).padding(SPACE_2XS), Some(POPOVER), Some(BORDER_INTERACTIVE), RADIUS_M, options);
    Node::group(Style::column().gap(SPACE_2XS), vec![trigger, list])
}

fn item_words(label: Option<&str>, description: Option<&str>, w: f64) -> Node {
    let mut words = Vec::new();
    if let Some(l) = label {
        words.push(Node::text(l, LABEL_SM_HEAVY, TEXT, w));
    }
    if let Some(d) = description.filter(|d| !d.is_empty()) {
        words.push(Node::text(d, LABEL_XS, TEXT_SECONDARY, w));
    }
    Node::group(Style::column().gap(SPACE_3XS).grow(1.0), words)
}

fn toggles(e: &Element, field: &Field, value: &Value, key: &str, w: f64) -> Node {
    let switch = e.type_name == "SwitchGroup";
    let rows = elems(e.prop("items"))
        .into_iter()
        .map(|it| {
            let name = s(it, "name").unwrap_or("");
            let on = match value.get(name) {
                Some(v) => v.truthy(),
                None => it.prop("defaultChecked").is_some_and(Value::truthy),
            };
            let control = if switch {
                self::switch(on, &format!("{key}/{name}"))
            } else if on {
                Node::boxed(Style::row().size(16.0, 16.0).center(), Some(ACCENT), None, RADIUS_S, vec![icon("check", 12.0, ON_ACCENT)])
            } else {
                Node::boxed(Style::new().size(16.0, 16.0), Some(SUNK), Some(BORDER_INTERACTIVE), RADIUS_S, Vec::new())
            };
            let control = Node::group(Style::row().height(LABEL_SM.line()).align(Align::Center), vec![control]);
            let words = item_words(s(it, "label"), s(it, "description"), w - 40.0);
            let kids = if switch { vec![words, control] } else { vec![control, words] };
            Node::group(Style::row().width(w).gap(SPACE_S).align(Align::Start), kids)
                .hit(Hit::Toggle { field: field.clone(), item: name.to_string() })
        })
        .collect();
    Node::group(Style::column().gap(SPACE_M), rows)
}

/// A switch drawn as a pill: knob right and accent fill when on.
fn switch(on: bool, key: &str) -> Node {
    let knob = Node::boxed(Style::new().size(14.0, 14.0), Some(ON_ACCENT), None, RADIUS_FULL, Vec::new()).keyed(format!("{key}/knob"));
    let (fill, stroke, justify) = if on { (ACCENT, None, Justify::End) } else { (ELEVATED, Some(BORDER_INTERACTIVE), Justify::Start) };
    Node::boxed(Style::row().size(32.0, 18.0).padding(2.0).align(Align::Center).justify(justify), Some(fill), stroke, RADIUS_FULL, vec![knob])
}

/// One labelled switch, two-way bound to a boolean `$var`.
fn toggle(e: &Element, field: Field, on: bool, key: &str, w: f64) -> Node {
    let words = item_words(s(e, "label"), None, w - 40.0);
    let control = Node::group(Style::row().height(LABEL_SM.line()).align(Align::Center), vec![switch(on, key)]);
    Node::group(Style::row().width(w).gap(SPACE_S).align(Align::Start), vec![words, control])
        .hit(Hit::Toggle { field, item: String::new() })
}

fn radios(e: &Element, field: &Field, value: &Value, w: f64) -> Node {
    let current = value.as_str().unwrap_or("");
    let rows = elems(e.prop("items"))
        .into_iter()
        .map(|it| {
            let v = s(it, "value").unwrap_or("");
            let dot = if v == current {
                Node::boxed(Style::row().size(16.0, 16.0).center(), Some(ACCENT), None, RADIUS_FULL, vec![Node::boxed(
                    Style::new().size(6.0, 6.0),
                    Some(ON_ACCENT),
                    None,
                    RADIUS_FULL,
                    Vec::new(),
                )])
            } else {
                Node::boxed(Style::new().size(16.0, 16.0), Some(SUNK), Some(BORDER_INTERACTIVE), RADIUS_FULL, Vec::new())
            };
            let dot = Node::group(Style::row().height(LABEL_SM.line()).align(Align::Center), vec![dot]);
            Node::group(Style::row().width(w).gap(SPACE_S).align(Align::Start), vec![dot, item_words(s(it, "label"), s(it, "description"), w - 24.0)])
                .hit(Hit::Choose { field: field.clone(), value: v.to_string() })
        })
        .collect();
    Node::group(Style::column().gap(SPACE_M), rows)
}

pub const KNOB: f64 = 16.0;

fn slider(e: &Element, field: Field, value: &Value, key: &str, w: f64) -> Node {
    let (min, max) = (n(e, "min").unwrap_or(0.0), n(e, "max").unwrap_or(100.0));
    let v = match value {
        Value::Arr(vs) => vs.first().map_or(min, Value::to_number),
        other => other.to_number(),
    };
    let frac = if max > min { ((v - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    let travel = w - KNOB;
    let bar = |width: f64, fill: Color| Node::boxed(Style::new().size(width.max(0.0), 4.0), Some(fill), None, RADIUS_FULL, Vec::new());
    let knob = Node::boxed(Style::new().size(KNOB, KNOB), Some(ON_ACCENT), Some(ACCENT), RADIUS_FULL, Vec::new()).keyed(format!("{key}/knob"));
    let track = Node::group(
        Style::row().size(w, 20.0).align(Align::Center),
        vec![bar(frac * travel, ACCENT), knob, bar((1.0 - frac) * travel, ELEVATED)],
    )
    .hit(Hit::Slide { field, min, max, step: n(e, "step").unwrap_or(1.0) });
    let head = Node::group(
        Style::row().width(w).justify(Justify::SpaceBetween),
        vec![Node::label(s(e, "label").unwrap_or(""), LABEL_SM_HEAVY, TEXT), Node::label(&js_number_string(v), LABEL_SM, TEXT_SECONDARY)],
    );
    Node::group(Style::column().width(w).gap(SPACE_S), vec![head, track])
}

fn image(e: &Element, w: f64) -> Node {
    let h = (w * 9.0 / 16.0).min(240.0);
    let caption = Node::text(s(e, "alt").unwrap_or(""), LABEL_XS, TEXT_SECONDARY, w - 2.0 * SPACE_M);
    Node::boxed(
        Style::column().size(w, h).center().gap(SPACE_XS).padding(SPACE_M),
        Some(SUNK),
        Some(BORDER),
        RADIUS_L,
        vec![icon("image", 24.0, TEXT_SECONDARY), caption],
    )
}

fn separator(e: &Element, w: f64) -> Node {
    let style = match s(e, "orientation") {
        Some("vertical") => Style::new().size(1.0, 24.0).align_self(Align::Stretch),
        _ => Style::new().size(w, 1.0),
    };
    Node::boxed(style, Some(BORDER), None, 0.0, Vec::new())
}

fn tag(e: &Element) -> Node {
    let (fill, ink) = match s(e, "variant") {
        Some("info") => (ACCENT.alpha(0.15), TEXT_INFO),
        Some("success") => (SUCCESS.alpha(0.15), TEXT_SUCCESS),
        Some("warning") => (ALERT.alpha(0.15), TEXT_ALERT),
        Some("danger") => (DANGER.alpha(0.15), TEXT_DANGER),
        _ => (ELEVATED, TEXT_SECONDARY),
    };
    let (h, ty) = match s(e, "size") {
        Some("sm") => (20.0, LABEL_XS),
        Some("lg") => (28.0, LABEL_SM_HEAVY),
        _ => (24.0, LABEL_XS),
    };
    let mut kids = Vec::new();
    if let Some(Value::Element(i)) = e.prop("icon") {
        let name = s(i, "name").unwrap_or("");
        match icon_svg(name, 12.0, ink) {
            Some(svg) => kids.push(Node::svg(svg, 12.0, 12.0)),
            None => return unsupported(&format!("Icon {name:?}"), 240.0),
        }
    }
    kids.push(Node::label(s(e, "text").unwrap_or(""), ty, ink));
    Node::boxed(
        Style::row().height(h).padding(pad(0.0, SPACE_S)).gap(SPACE_2XS).align(Align::Center).align_self(Align::Start),
        Some(fill),
        None,
        RADIUS_S,
        kids,
    )
}


fn legend(items: &[(String, Color)], w: f64) -> Node {
    let keys = items
        .iter()
        .map(|(name, c)| {
            Node::group(Style::row().gap(SPACE_XS).align(Align::Center), vec![
                Node::boxed(Style::new().size(8.0, 8.0), Some(*c), None, RADIUS_FULL, Vec::new()),
                Node::label(name, LABEL_XS, TEXT_SECONDARY),
            ])
        })
        .collect();
    wrap_rows(keys, w, SPACE_M)
}

/// `**bold**`, `*em*`, `` `code` `` and links reduced to their text.
fn md_inline(line: &str) -> String {
    let mut out = line.replace("**", "").replace("__", "").replace('`', "");
    // [text](url) -> text
    while let (Some(a), Some(b)) = (out.find("]("), out.find('[')) {
        let Some(end) = out[a..].find(')').map(|e| a + e) else { break };
        if b > a {
            break;
        }
        out = format!("{}{}{}", &out[..b], &out[b + 1..a], &out[end + 1..]);
    }
    out
}

/// A simple Markdown reading: headings, bullet and numbered lists, fenced
/// code, paragraphs; inline marks are dropped.
fn markdown(e: &Element, w: f64) -> Node {
    let (fill, stroke, p) = match s(e, "variant") {
        Some("card") => (Some(SURFACE), Some(BORDER), SPACE_L),
        Some("sunk") => (Some(SUNK), None, SPACE_L),
        _ => (None, None, 0.0),
    };
    let inner = w - 2.0 * p;
    let mut blocks = Vec::new();
    let mut code: Option<Vec<String>> = None;
    for raw in s(e, "textMarkdown").unwrap_or("").lines() {
        let line = raw.trim_end();
        if line.trim_start().starts_with("```") {
            match code.take() {
                Some(lines) => blocks.push(code_lines(&lines.join("\n"), None, inner)),
                None => code = Some(Vec::new()),
            }
            continue;
        }
        if let Some(c) = code.as_mut() {
            c.push(line.to_string());
            continue;
        }
        let t = line.trim_start();
        if t.is_empty() {
            continue;
        }
        let hashes = t.chars().take_while(|c| *c == '#').count();
        if hashes > 0 && t[hashes..].starts_with(' ') {
            let ty = if hashes <= 2 { HEADING_SM } else { BODY_SM_HEAVY };
            blocks.push(Node::text(&md_inline(t[hashes..].trim()), ty, TEXT, inner));
            continue;
        }
        let number = t.split_once(". ").filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        let (mark, rest) = if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ ")) {
            ("•".to_string(), rest)
        } else if let Some((n, rest)) = number {
            (format!("{n}."), rest)
        } else {
            blocks.push(Node::text(&md_inline(t), BODY_SM, TEXT, inner));
            continue;
        };
        let indent = (line.len() - t.len()) as f64 * 4.0;
        blocks.push(Node::group(Style::row().width(inner).gap(SPACE_S).align(Align::Start).padding(Insets { top: 0.0, right: 0.0, bottom: 0.0, left: indent }), vec![
            Node::group(Style::row().width(16.0), vec![Node::label(&mark, BODY_SM, TEXT_SECONDARY)]),
            Node::text(&md_inline(rest), BODY_SM, TEXT, inner - 24.0 - indent),
        ]));
    }
    if let Some(lines) = code {
        blocks.push(code_lines(&lines.join("\n"), None, inner));
    }
    Node::boxed(Style::column().width(w).padding(p).gap(SPACE_S), fill, stroke, RADIUS_3XL, blocks)
}

fn code_lines(code: &str, language: Option<&str>, w: f64) -> Node {
    let inner = w - 2.0 * SPACE_M;
    let mut kids = Vec::new();
    if let Some(l) = language.filter(|l| !l.is_empty()) {
        kids.push(Node::label(l, LABEL_XS, TEXT_SECONDARY));
    }
    for line in code.lines() {
        let line = line.replace('\t', "    ");
        let indent = (line.len() - line.trim_start().len()) as f64 * text_width(" ", LABEL_SM);
        kids.push(if line.trim().is_empty() {
            Node::group(Style::new().height(LABEL_SM.line()), Vec::new())
        } else {
            Node::group(
                Style::row().padding(Insets { top: 0.0, right: 0.0, bottom: 0.0, left: indent }),
                vec![Node::text(line.trim_start(), LABEL_SM, TEXT, inner - indent)],
            )
        });
    }
    Node::boxed(Style::column().width(w).padding(SPACE_M).gap(SPACE_3XS), Some(SUNK), Some(BORDER), RADIUS_L, kids)
}

fn code_block(e: &Element, w: f64) -> Node {
    code_lines(s(e, "codeString").unwrap_or(""), s(e, "language"), w)
}

fn text_callout(e: &Element, w: f64) -> Node {
    let (fill, ink) = match s(e, "variant") {
        Some("info") => (ACCENT.alpha(0.1), TEXT_INFO),
        Some("warning") => (ALERT.alpha(0.1), TEXT_ALERT),
        Some("success") => (SUCCESS.alpha(0.1), TEXT_SUCCESS),
        Some("danger") => (DANGER.alpha(0.1), TEXT_DANGER),
        _ => (SUNK, TEXT),
    };
    let inner = w - 2.0 * SPACE_M;
    let mut words = Vec::new();
    if let Some(t) = s(e, "title") {
        words.push(Node::text(t, LABEL_SM_HEAVY, ink, inner));
    }
    if let Some(t) = s(e, "description") {
        words.push(Node::text(t, BODY_SM, TEXT_SECONDARY, inner));
    }
    Node::boxed(Style::column().width(w).padding(SPACE_M).gap(SPACE_3XS), Some(fill), None, RADIUS_L, words)
}

fn inline_header(e: &Element, w: f64) -> Node {
    let mut kids = vec![Node::text(s(e, "heading").unwrap_or(""), HEADING_SM, TEXT, w)];
    if let Some(d) = s(e, "description") {
        kids.push(Node::text(d, BODY_SM, TEXT_SECONDARY, w));
    }
    Node::group(Style::column().width(w).gap(SPACE_3XS), kids)
}

fn list_block(e: &Element, w: f64) -> Node {
    let small = s(e, "size") == Some("small");
    let images = s(e, "variant") == Some("image");
    let badge = if small { 20.0 } else { 28.0 };
    let inner = w - badge - SPACE_M - 2.0 * SPACE_S;
    let items = elems(e.prop("items"));
    let mut rows = Vec::new();
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            rows.push(Node::boxed(Style::new().size(w, 1.0), Some(BORDER), None, 0.0, Vec::new()));
        }
        let mark = if images {
            Node::boxed(Style::row().size(badge, badge).center(), Some(ELEVATED), None, RADIUS_M, vec![icon("image", badge * 0.5, TEXT_SECONDARY)])
        } else {
            let mut number = Node::label(&(i + 1).to_string(), LABEL_XS, TEXT);
            if let Look::Text { anchor, .. } = &mut number.look {
                *anchor = Anchor::Middle;
            }
            Node::boxed(Style::row().size(badge, badge).center(), Some(ELEVATED), None, RADIUS_FULL, vec![number])
        };
        let mut words = vec![Node::text(s(it, "title").unwrap_or(""), if small { LABEL_SM } else { BODY_SM_HEAVY }, TEXT, inner)];
        if let Some(sub) = s(it, "subtitle") {
            words.push(Node::text(sub, LABEL_XS, TEXT_SECONDARY, inner));
        }
        let mut kids = vec![mark, Node::group(Style::column().gap(SPACE_3XS).grow(1.0), words)];
        let action = it.prop("action").cloned();
        if action.is_some() {
            kids.push(icon("chevron-right", 16.0, TEXT_SECONDARY));
        }
        let row = Node::group(Style::row().width(w).padding(pad(if small { SPACE_XS } else { SPACE_S }, 0.0)).gap(SPACE_M).align(Align::Center), kids);
        rows.push(match action {
            Some(action) => row.hit(Hit::Button {
                label: s(it, "actionLabel").or(s(it, "title")).unwrap_or("").to_string(),
                action,
                form: None,
            }),
            None => row,
        });
    }
    Node::group(Style::column().width(w), rows)
}

fn icon_button(e: &Element, form: Option<&str>) -> Node {
    let side = match s(e, "size") {
        Some("extra-small") => 24.0,
        Some("small") => 32.0,
        Some("large") => 40.0,
        _ => 36.0,
    };
    let (fill, stroke, ink) = match s(e, "variant") {
        Some("secondary") => (Some(ELEVATED), Some(BORDER_INTERACTIVE), TEXT),
        Some("tertiary") => (None, None, TEXT),
        _ => (Some(ACCENT), None, ON_ACCENT),
    };
    let radius = if s(e, "shape") == Some("circle") { RADIUS_FULL } else { RADIUS_M };
    let glyph = match e.prop("icon") {
        Some(Value::Element(i)) => icon_svg(s(i, "name").unwrap_or(""), side * 0.5, ink).map(|svg| Node::svg(svg, side * 0.5, side * 0.5)),
        _ => None,
    };
    let glyph = glyph.unwrap_or_else(|| icon("circle", side * 0.5, ink));
    Node::boxed(Style::row().size(side, side).center().align_self(Align::Start), fill, stroke, radius, vec![glyph]).hit(Hit::Button {
        label: s(e, "name").unwrap_or("").to_string(),
        action: e.prop("action").cloned().unwrap_or(Value::Null),
        form: form.map(str::to_string),
    })
}

/// Text / BoldText: a value over an optional subtext.
fn value_text(e: &Element, w: f64) -> Node {
    let bold = e.type_name == "BoldText";
    let ty = match (s(e, "size"), bold) {
        (Some("xs"), false) => LABEL_XS,
        (Some("xs"), true) => LABEL_XS,
        (Some("md"), false) => BODY,
        (Some("md"), true) => BODY_LG_HEAVY,
        (Some("lg"), false) => BODY_LG,
        (Some("lg"), true) => HEADING_SM,
        (_, false) => BODY_SM,
        (_, true) => BODY_SM_HEAVY,
    };
    let mut kids = vec![Node::text(s(e, "value").unwrap_or(""), ty, TEXT, w)];
    if let Some(sub) = s(e, "subtext") {
        let color = match (s(e, "subtextVariant"), sub.trim_start().chars().next()) {
            (Some("metric"), Some('-')) => TEXT_DANGER,
            (Some("metric"), _) => TEXT_SUCCESS,
            _ => TEXT_SECONDARY,
        };
        kids.push(Node::text(sub, LABEL_XS, color, w));
    }
    Node::group(Style::column().width(w).gap(SPACE_3XS), kids)
}

fn icon_text(e: &Element, w: f64) -> Node {
    let px = match s(e, "iconSize") {
        Some("xs") => 12.0,
        Some("s") | Some("sm") => 14.0,
        Some("l") | Some("lg") => 20.0,
        Some("xl") => 24.0,
        _ => 16.0,
    };
    let (fill, ink) = match s(e, "iconVariant") {
        Some("info") => (Some(ACCENT.alpha(0.15)), TEXT_INFO),
        Some("success") => (Some(SUCCESS.alpha(0.15)), TEXT_SUCCESS),
        Some("warning") => (Some(ALERT.alpha(0.15)), TEXT_ALERT),
        Some("danger") => (Some(DANGER.alpha(0.15)), TEXT_DANGER),
        Some("inverted") | Some("filled") => (Some(TEXT), SURFACE.alpha(1.0)),
        Some("soft") => (Some(ELEVATED), TEXT),
        _ => (None, TEXT_SECONDARY),
    };
    let glyph = match e.prop("icon") {
        Some(Value::Element(i)) => icon_svg(s(i, "name").unwrap_or(""), px, ink).map(|svg| Node::svg(svg, px, px)),
        _ => None,
    }
    .unwrap_or_else(|| icon("circle", px, ink));
    let side = px + if fill.is_some() { 2.0 * SPACE_XS } else { 0.0 };
    let glyph = Node::boxed(Style::row().size(side, side).center(), fill, None, RADIUS_M, vec![glyph]);
    let vertical = s(e, "layout") == Some("vertical");
    let inner = if vertical { w } else { w - side - SPACE_S };
    let ty = if e.prop("bold") == Some(&Value::Bool(true)) { LABEL_SM_HEAVY } else { LABEL_SM };
    let mut words = vec![Node::text(s(e, "title").unwrap_or(""), ty, TEXT, inner)];
    if let Some(sub) = s(e, "subtitle") {
        words.push(Node::text(sub, LABEL_XS, TEXT_SECONDARY, inner));
    }
    let words = Node::group(Style::column().gap(SPACE_3XS), words);
    if vertical {
        Node::group(Style::column().gap(SPACE_XS).align(Align::Start), vec![glyph, words])
    } else {
        Node::group(Style::row().gap(SPACE_S).align(Align::Center), vec![glyph, words])
    }
}

fn metric(e: &Element, w: f64) -> Node {
    let mut line = vec![Node::label(s(e, "value").unwrap_or(""), HEADING_SM, TEXT)];
    if let Some(prev) = s(e, "previousValue") {
        // No text decorations in Node yet: the previous value is drawn dimmed, not struck through.
        line.push(Node::label(prev, LABEL_SM, TEXT_DISABLED));
    }
    if let Some(trend) = e.prop("trend") {
        let up = trend.get("direction").and_then(Value::as_str) != Some("down");
        let v = trend.get("value").map_or(0.0, Value::to_number);
        let (ink, fill, glyph) = if up { (TEXT_SUCCESS, SUCCESS.alpha(0.15), "trending-up") } else { (TEXT_DANGER, DANGER.alpha(0.15), "trending-down") };
        line.push(Node::boxed(
            Style::row().height(20.0).padding(pad(0.0, SPACE_XS)).gap(SPACE_2XS).align(Align::Center),
            Some(fill),
            None,
            RADIUS_S,
            vec![icon(glyph, 12.0, ink), Node::label(&format!("{}%", js_number_string(v)), LABEL_XS, ink)],
        ));
    }
    let mut kids = vec![Node::group(Style::row().gap(SPACE_S).align(Align::Center), line)];
    if let Some(sub) = s(e, "subtext") {
        kids.push(Node::text(sub, LABEL_XS, TEXT_SECONDARY, w));
    }
    Node::group(Style::column().width(w).gap(SPACE_3XS), kids)
}

fn picture(alt: &str, w: f64, h: f64, caption: bool) -> Node {
    let mut kids = vec![icon("image", (h * 0.3).clamp(12.0, 24.0), TEXT_SECONDARY)];
    if caption && !alt.is_empty() {
        kids.push(Node::text(alt, LABEL_XS, TEXT_SECONDARY, w - 2.0 * SPACE_S));
    }
    Node::boxed(Style::column().size(w, h).center().gap(SPACE_XS).padding(SPACE_S), Some(SUNK), Some(BORDER), RADIUS_L, kids).clipped()
}

fn gallery(e: &Element, w: f64) -> Node {
    let images: Vec<&Value> = match e.prop("images") {
        Some(Value::Arr(items)) => items.iter().collect(),
        _ => Vec::new(),
    };
    let cols = if w < 300.0 { 2.0 } else { 3.0 };
    let side = (w - SPACE_S * (cols - 1.0)) / cols;
    let tiles = images
        .iter()
        .map(|img| {
            let alt = img.get("alt").and_then(Value::as_str).unwrap_or("");
            let mut kids = vec![picture(alt, side, side * 0.75, true)];
            if let Some(d) = img.get("details").and_then(Value::as_str) {
                kids.push(Node::text(d, LABEL_XS, TEXT_SECONDARY, side));
            }
            Node::group(Style::column().width(side).gap(SPACE_2XS), kids)
        })
        .collect();
    wrap_rows(tiles, w, SPACE_S)
}

fn image_text(e: &Element, w: f64) -> Node {
    let large = e.type_name == "ImageTextLarge";
    let vertical = large || s(e, "layout") == Some("vertical");
    let side = if large { w } else { n(e, "imageSize").unwrap_or(40.0) };
    let pic = if large { picture(s(e, "alt").unwrap_or(""), w, (w * 9.0 / 16.0).min(200.0), true) } else { picture("", side, side, false) };
    let inner = if vertical { w } else { w - side - SPACE_S };
    let ty = if e.prop("bold") == Some(&Value::Bool(true)) { LABEL_SM_HEAVY } else { LABEL_SM };
    let mut words = vec![Node::text(s(e, "title").unwrap_or(""), ty, TEXT, inner)];
    if let Some(sub) = s(e, "subtitle") {
        words.push(Node::text(sub, LABEL_XS, TEXT_SECONDARY, inner));
    }
    let words = Node::group(Style::column().gap(SPACE_3XS), words);
    if vertical {
        Node::group(Style::column().gap(SPACE_S).align(Align::Start), vec![pic, words])
    } else {
        Node::group(Style::row().gap(SPACE_S).align(Align::Center), vec![pic, words])
    }
}

/// The values a Chips / OptionCards group starts with.
fn defaults(e: &Element) -> Vec<String> {
    match e.prop("defaultValue") {
        Some(Value::Str(v)) => vec![v.clone()],
        Some(Value::Arr(vs)) => vs.iter().map(Value::to_js_string).collect(),
        _ => Vec::new(),
    }
}

fn chips(e: &Element, w: f64) -> Node {
    let on = defaults(e);
    let items = elems(e.prop("items"))
        .into_iter()
        .map(|c| {
            let selected = s(c, "value").is_some_and(|v| on.iter().any(|o| o == v));
            let disabled = c.prop("disabled").is_some_and(Value::truthy);
            let ink = if disabled { TEXT_DISABLED } else { TEXT };
            let mut kids = Vec::new();
            if let Some(Value::Element(i)) = c.prop("icon") {
                if let Some(svg) = icon_svg(s(i, "name").unwrap_or(""), 14.0, ink) {
                    kids.push(Node::svg(svg, 14.0, 14.0));
                }
            }
            kids.push(Node::label(s(c, "label").unwrap_or(""), LABEL_SM, ink));
            let (fill, stroke) = if selected { (ELEVATED, TEXT_SECONDARY) } else { (SUNK, BORDER_INTERACTIVE) };
            Node::boxed(Style::row().height(32.0).padding(pad(0.0, SPACE_M)).gap(SPACE_XS).align(Align::Center), Some(fill), Some(stroke), RADIUS_FULL, kids)
        })
        .collect();
    wrap_rows(items, w, SPACE_S)
}

fn option_cards(e: &Element, w: f64) -> Node {
    let on = defaults(e);
    let items = elems(e.prop("items"));
    let cols = if w < 300.0 { 1.0 } else { 2.0 };
    let cw = (w - SPACE_S * (cols - 1.0)) / cols;
    let cards = items
        .into_iter()
        .map(|c| {
            let selected = s(c, "value").is_some_and(|v| on.iter().any(|o| o == v));
            let disabled = c.prop("disabled").is_some_and(Value::truthy);
            let inner = cw - 2.0 * SPACE_M;
            let mut kids = Vec::new();
            match c.prop("topContent") {
                Some(Value::Element(t)) if t.type_name == "Icon" => {
                    if let Some(svg) = icon_svg(s(t, "name").unwrap_or(""), 20.0, TEXT) {
                        kids.push(Node::svg(svg, 20.0, 20.0));
                    }
                }
                Some(Value::Element(t)) => kids.push(picture(s(t, "alt").unwrap_or(""), inner, 80.0, false)),
                _ => {}
            }
            kids.push(Node::text(s(c, "title").unwrap_or(""), LABEL_SM_HEAVY, if disabled { TEXT_DISABLED } else { TEXT }, inner));
            if let Some(sub) = s(c, "subtitle") {
                kids.push(Node::text(sub, LABEL_XS, TEXT_SECONDARY, inner));
            }
            let (fill, stroke) = if selected { (ELEVATED, TEXT_SECONDARY) } else { (SUNK, BORDER_INTERACTIVE) };
            Node::boxed(Style::column().width(cw).padding(SPACE_M).gap(SPACE_XS), Some(fill), Some(stroke), RADIUS_L, kids)
        })
        .collect();
    wrap_rows(cards, w, SPACE_S)
}
