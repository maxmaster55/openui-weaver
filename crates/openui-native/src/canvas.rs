//! `Canvas`: a small drawing (rect, circle, line, path, text, arc) whose
//! props are already-evaluated values, so `$vars` and `$t` drive it.

use std::fmt::Write;

use openui_lang::value::{Element, Value};

use crate::node::esc;
use crate::text::FAMILY;
use crate::theme::{Color, ACCENT, CHART, ELEVATED, SURFACE, TEXT, TEXT_SECONDARY};

const WRITE: &str = "writing to a String cannot fail";

/// A number prop: a slider's `[v]` counts as `v`; anything non-finite is 0.
fn num(e: &Element, k: &str) -> Option<f64> {
    let v = match e.prop(k)? {
        Value::Arr(items) => items.first()?.to_number(),
        Value::Null => return None,
        other => other.to_number(),
    };
    Some(if v.is_finite() { v } else { 0.0 })
}

fn get(e: &Element, k: &str) -> f64 {
    num(e, k).unwrap_or(0.0)
}

/// A theme token or a plain CSS colour; anything that could break out of
/// the attribute is refused (`None`).
pub fn colour(name: &str) -> Option<String> {
    let token = |c: Color| Some(c.css());
    match name {
        "accent" => token(ACCENT),
        "text" => token(TEXT),
        "muted" => token(TEXT_SECONDARY),
        "surface" => token(SURFACE),
        "elevated" => token(ELEVATED),
        "none" => Some("none".into()),
        _ => {
            if let Some(i) = name.strip_prefix("chart").and_then(|i| i.parse::<usize>().ok()) {
                return CHART.get(i.checked_sub(1)?).copied().and_then(token);
            }
            let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "#(),.% ".contains(c));
            plain.then(|| name.to_owned())
        }
    }
}

fn paint(e: &Element, k: &str, default: Option<Color>) -> String {
    match e.prop(k).and_then(Value::as_str).and_then(colour) {
        Some(c) => c,
        None => default.map_or_else(|| "none".into(), Color::css),
    }
}

/// SVG path data only: commands, numbers and separators.
fn path_data(d: &str) -> Option<&str> {
    d.chars().all(|c| "MLHVCSQTAZmlhvcsqtaz0123456789.,-+eE ".contains(c)).then_some(d)
}

/// The point at `deg` clockwise from 12 o'clock.
fn polar(cx: f64, cy: f64, r: f64, deg: f64) -> (f64, f64) {
    let a = deg.to_radians();
    (cx + r * a.sin(), cy - r * a.cos())
}

/// One shape as SVG, in canvas units; unknown or broken shapes draw nothing.
fn shape(e: &Element, out: &mut String) {
    let p = |k| get(e, k);
    match e.type_name.as_str() {
        "Rect" => write!(
            out,
            r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{:.2}" fill="{}"/>"#,
            p("x"),
            p("y"),
            p("w").max(0.0),
            p("h").max(0.0),
            p("radius").max(0.0),
            paint(e, "fill", Some(ACCENT))
        ),
        "Circle" => write!(
            out,
            r#"<circle cx="{:.2}" cy="{:.2}" r="{:.2}" fill="{}"/>"#,
            p("cx"),
            p("cy"),
            p("r").max(0.0),
            paint(e, "fill", Some(ACCENT))
        ),
        "Line" => write!(
            out,
            r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{}" stroke-width="{:.2}" stroke-linecap="round"/>"#,
            p("x1"),
            p("y1"),
            p("x2"),
            p("y2"),
            paint(e, "stroke", Some(TEXT_SECONDARY)),
            num(e, "width").unwrap_or(2.0).max(0.0)
        ),
        "Path" => match e.prop("d").and_then(Value::as_str).and_then(path_data) {
            Some(d) => write!(
                out,
                r#"<path d="{d}" fill="{}" stroke="{}" stroke-width="{:.2}" stroke-linecap="round" stroke-linejoin="round"/>"#,
                paint(e, "fill", None),
                paint(e, "stroke", Some(TEXT_SECONDARY)),
                num(e, "width").unwrap_or(2.0).max(0.0)
            ),
            None => Ok(()),
        },
        "TextAt" => write!(
            out,
            r#"<text x="{:.2}" y="{:.2}" font-family="{FAMILY}" font-size="{:.2}" text-anchor="middle" fill="{}">{}</text>"#,
            p("x"),
            p("y"),
            num(e, "size").unwrap_or(14.0).max(1.0),
            paint(e, "fill", Some(TEXT)),
            esc(&e.prop("text").map(Value::to_js_string).unwrap_or_default())
        ),
        "Arc" => {
            let (cx, cy, r) = (p("cx"), p("cy"), p("r").max(0.0));
            let (start, end) = (p("start"), p("end"));
            let stroke = paint(e, "stroke", Some(ACCENT));
            let width = num(e, "width").unwrap_or(4.0).max(0.0);
            let sweep = (end - start).clamp(-360.0, 360.0);
            if sweep.abs() >= 359.99 {
                write!(out, r#"<circle cx="{cx:.2}" cy="{cy:.2}" r="{r:.2}" fill="none" stroke="{stroke}" stroke-width="{width:.2}"/>"#)
            } else {
                let (x0, y0) = polar(cx, cy, r, start);
                let (x1, y1) = polar(cx, cy, r, start + sweep);
                let large = u8::from(sweep.abs() > 180.0);
                let dir = u8::from(sweep > 0.0);
                write!(
                    out,
                    r#"<path d="M{x0:.2} {y0:.2} A{r:.2} {r:.2} 0 {large} {dir} {x1:.2} {y1:.2}" fill="none" stroke="{stroke}" stroke-width="{width:.2}" stroke-linecap="round"/>"#
                )
            }
        }
        _ => Ok(()),
    }
    .expect(WRITE);
}

/// The canvas drawn `w` wide: its SVG fragment and height.
pub fn draw(e: &Element, w: f64) -> (String, f64) {
    let cw = num(e, "width").filter(|v| *v > 0.0).unwrap_or(w);
    let ch = num(e, "height").filter(|v| *v > 0.0).unwrap_or(cw * 0.5);
    let k = w / cw;
    let mut s = format!(r#"<g transform="scale({k:.4})">"#);
    let shapes: Vec<&Element> = match e.prop("shapes") {
        Some(Value::Arr(items)) => items.iter().filter_map(|v| if let Value::Element(e) = v { Some(&**e) } else { None }).collect(),
        Some(Value::Element(e)) => vec![e],
        _ => Vec::new(),
    };
    for sh in shapes {
        shape(sh, &mut s);
    }
    s.push_str("</g>");
    (s, ch * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, props: &[(&str, Value)]) -> Element {
        Element { type_name: name.into(), props: props.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), statement_id: None }
    }

    #[test]
    fn shapes_scale_and_refuse_injection() {
        let c = el("Circle", &[("cx", Value::Num(50.0)), ("cy", Value::Num(25.0)), ("r", Value::Arr(vec![Value::Num(10.0)]))]);
        let t = el("TextAt", &[("x", Value::Num(0.0)), ("y", Value::Num(0.0)), ("text", Value::Str("<b>".into()))]);
        let bad = el("Path", &[("d", Value::Str("M0 0\"/><script/>".into()))]);
        let canvas = el(
            "Canvas",
            &[
                ("shapes", Value::Arr(vec![Value::Element(Box::new(c)), Value::Element(Box::new(t)), Value::Element(Box::new(bad))])),
                ("width", Value::Num(100.0)),
                ("height", Value::Num(50.0)),
            ],
        );
        let (svg, h) = draw(&canvas, 200.0);
        assert_eq!(h, 100.0);
        assert!(svg.starts_with(r#"<g transform="scale(2.0000)">"#));
        assert!(svg.contains(r#"r="10.00""#), "a slider's [v] is v: {svg}");
        assert!(svg.contains("&lt;b&gt;") && !svg.contains("script"), "{svg}");
        assert_eq!(colour("red\" onload=\"x"), None);
        assert_eq!(colour("chart2").as_deref(), Some(CHART[1].css().as_str()));
    }

    #[test]
    fn arcs_go_clockwise_from_twelve() {
        let arc = el("Arc", &[("cx", Value::Num(0.0)), ("cy", Value::Num(0.0)), ("r", Value::Num(10.0)), ("start", Value::Num(0.0)), ("end", Value::Num(90.0))]);
        let mut s = String::new();
        shape(&arc, &mut s);
        assert!(s.contains("M0.00 -10.00 A10.00 10.00 0 0 1 10.00 -0.00") || s.contains("M0.00 -10.00 A10.00 10.00 0 0 1 10.00 0.00"), "{s}");
    }
}
