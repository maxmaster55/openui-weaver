//! Render a complete OpenUI Lang file to a PNG, headless. Used for the README
//! images (`docs/hero.oui` -> `docs/hero.png`).
//!
//! `cargo run --release -p openui-native-demo --example render -- in.oui out.png [width]`

use openui_lang::parser::StreamParser;
use openui_native::{library, NoTools, Surface};
use tiny_skia::{Color, Pixmap, Transform};

const MARGIN: f32 = 24.0;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, out, rest @ ..] = args.as_slice() else {
        return Err("usage: render <in.oui> <out.png> [width]".into());
    };
    let width: f64 = match rest.first() {
        Some(w) => w.parse().map_err(|e| format!("width {w}: {e}"))?,
        None => 720.0,
    };
    let source = std::fs::read_to_string(input).map_err(|e| format!("{input}: {e}"))?;
    let result = StreamParser::new(library()).push(&source, true);
    let mut surface = Surface::new(library(), result, width, Box::new(NoTools), false)?;
    if surface.has_issues() {
        eprintln!("warning: {input} has parse or validation issues");
    }
    let (w, h) = (width as f32 + 2.0 * MARGIN, surface.height() as f32 + 2.0 * MARGIN);
    let mut canvas = Pixmap::new(w.ceil() as u32, h.ceil() as u32).ok_or("empty surface")?;
    canvas.fill(Color::from_rgba8(10, 10, 10, 255));
    surface.draw(&mut canvas.as_mut(), Transform::from_translate(MARGIN, MARGIN), 1.0)?;
    canvas.save_png(out).map_err(|e| e.to_string())?;
    println!("wrote {out} ({}x{})", canvas.width(), canvas.height());
    Ok(())
}
