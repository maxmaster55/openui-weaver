//! The README's "use it as a library" snippet, kept compiling: stream an OpenUI
//! Lang reply into an `openui_native::Surface` chunk by chunk and save the
//! settled frame as a PNG. Headless, so no display is needed.
//!
//! `cargo run --release -p openui-native-demo --example library -- out.png`

use openui_lang::parser::StreamParser;
use openui_native::{library, Key, NoTools, Surface};
use tiny_skia::{Pixmap, Transform};

fn main() -> Result<(), String> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "library.png".into());
    let reply = "root = Card([title, body])\ntitle = CardHeader(\"Hello from Rust\")\nbody = TextContent(\"Drawn natively, no webview.\")\n";
    let chunks: Vec<&str> = reply.split_inclusive(' ').collect();

    // The first chunk mounts the surface; every later chunk updates it in place.
    let mut parser = StreamParser::new(library());
    let mut surface = Surface::new(library(), parser.push(chunks[0], false), 480.0, Box::new(NoTools), true)?;
    for (i, chunk) in chunks.iter().enumerate().skip(1) {
        surface.update(parser.push(chunk, i + 1 == chunks.len()));
        surface.advance(1.0 / 60.0); // springs keep running between chunks
    }
    while surface.advance(1.0 / 60.0) {} // let reveals and count-ups settle

    // Input: presses return host events, keys go to the focused field.
    for e in surface.press(10.0, 10.0) {
        println!("event {} {}", e.kind, e.message);
    }
    surface.key(Key::Char('a'));

    // Draw into any caller-owned buffer (a window, a screenshot); here, a PNG.
    let mut canvas = Pixmap::new(480, surface.height().ceil() as u32).ok_or("empty surface")?;
    surface.draw(&mut canvas.as_mut(), Transform::identity(), 1.0)?;
    canvas.save_png(&out).map_err(|e| e.to_string())?;
    println!("wrote {out} ({}x{})", canvas.width(), canvas.height());
    Ok(())
}
