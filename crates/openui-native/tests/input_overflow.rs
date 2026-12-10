//! A long Input value stays inside its box: it wraps (up to four lines) and
//! scrolls to its end; text never paints outside the field.

use openui_lang::parser::parse;
use openui_native::theme::SPACE_M;
use openui_native::{library, Hit, NoTools, Surface};
use tiny_skia::{Color, Pixmap, Transform};

const WIDTH: f64 = 480.0;
const PAD: f64 = 16.0;
const BG: [u8; 4] = [10, 10, 10, 255];

fn input(value: &str) -> String {
    let lit = serde_json::Value::from(value).to_string();
    format!(r#"root = Input("question", "Where do I change the display scale?", "text", null, {lit})"#)
}

fn surface(src: &str) -> Surface {
    Surface::new(library(), parse(src, library()), WIDTH, Box::new(NoTools), false).expect("Inter is installed")
}

fn render(s: &mut Surface) -> Pixmap {
    let mut pm = Pixmap::new((WIDTH + 2.0 * PAD) as u32, (s.height() + 2.0 * PAD).ceil() as u32).expect("non-empty");
    pm.fill(Color::from_rgba8(BG[0], BG[1], BG[2], BG[3]));
    s.draw(&mut pm.as_mut(), Transform::from_translate(PAD as f32, PAD as f32), 1.0).expect("renders");
    pm
}

fn input_rect(s: &Surface) -> tiny_skia::Rect {
    let (_, r) = s.hits().into_iter().find(|(h, _)| matches!(h, Hit::Edit(_))).expect("the input is hit-testable");
    tiny_skia::Rect::from_xywh((r.x + PAD) as f32, (r.y + PAD) as f32, r.width as f32, r.height as f32).expect("valid rect")
}

/// Non-background pixels outside `r` (antialiased edges allowed a pixel).
fn painted_outside(pm: &Pixmap, r: tiny_skia::Rect) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for y in 0..pm.height() {
        for x in 0..pm.width() {
            let (fx, fy) = (x as f32, y as f32);
            let inside = fx >= r.left() - 1.0 && fx < r.right() + 1.0 && fy >= r.top() - 1.0 && fy < r.bottom() + 1.0;
            let p = pm.pixel(x, y).expect("in range");
            if !inside && [p.red(), p.green(), p.blue()] != [BG[0], BG[1], BG[2]] {
                out.push((x, y));
            }
        }
    }
    out
}

fn long_value(chars: usize) -> String {
    "where do I change the display scale on this laptop so text is bigger ".repeat(chars / 60 + 1).chars().take(chars).collect::<String>() + "▏"
}

#[test]
fn a_200_char_value_never_paints_outside_the_input() {
    for value in [long_value(200), "x".repeat(200) + "▏", long_value(2000), "🙂".repeat(200) + "▏"] {
        let mut s = surface(&input(&value));
        let r = input_rect(&s);
        let pm = render(&mut s);
        let out = painted_outside(&pm, r);
        assert!(out.is_empty(), "{} pixels painted outside the input {r:?}, first {:?}", out.len(), &out[..out.len().min(5)]);
        assert!(r.right() <= (WIDTH + PAD) as f32 + 0.5, "the box stays in the surface: {r:?}");
    }
}

/// The text keeps to the field's padding: it is drawn in the font it was
/// measured in (a trailing host caret does not pull the line into a fallback font).
#[test]
fn a_long_value_with_a_host_caret_keeps_to_the_padding() {
    for value in [long_value(200), long_value(60), "x".repeat(200) + "▏"] {
        let mut s = surface(&input(&value));
        let r = input_rect(&s);
        let pm = render(&mut s);
        let mid = (r.top() + r.height() / 2.0) as u32;
        let fill = pm.pixel(r.left() as u32 + 4, mid).expect("in range");
        let left = (r.right() - SPACE_M as f32 + 2.0) as u32;
        for y in (r.top() as u32 + 3)..(r.bottom() as u32 - 3) {
            for x in left..(r.right() as u32 - 3) {
                assert_eq!(pm.pixel(x, y).expect("in range"), fill, "text in the right padding at ({x},{y}) of {r:?} for {value:?}");
            }
        }
    }
}

#[test]
fn a_long_value_grows_the_field_up_to_four_lines() {
    let one = input_rect(&surface(&input("short question▏"))).height();
    assert_eq!(one, 40.0, "a short value keeps the one-line field");
    let two = input_rect(&surface(&input(&("word ".repeat(20) + "▏")))).height();
    assert!(two > one, "a value longer than a line grows the field: {one} -> {two}");
    let capped = input_rect(&surface(&input(&long_value(2000)))).height();
    assert!(capped > two);
    assert_eq!(capped, input_rect(&surface(&input(&long_value(4000)))).height(), "growth stops at four lines");
}
