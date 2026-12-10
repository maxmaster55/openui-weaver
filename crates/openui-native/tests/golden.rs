//! Golden PNGs: every case in tests/cases renders at rest to tests/golden/<case>.png.
//! `UPDATE_GOLDEN=1 cargo test -p openui-native --test golden` rewrites them.

use std::path::Path;

use openui_lang::parser::parse;
use openui_native::{library, NoTools, Surface};

const WIDTH: f64 = 480.0;
/// OpenUI's dark page background (`--openui-background`).
pub const PAGE: &str = "#0a0a0a";

fn render(src: &str) -> tiny_skia::Pixmap {
    let result = parse(src, library());
    let issues: Vec<_> = result.errors.iter().filter(|i| i.component != "Bogus").collect();
    assert!(issues.is_empty(), "case does not parse cleanly: {issues:?}");
    let s = Surface::new(library(), result, WIDTH, Box::new(NoTools), false).expect("Inter is installed");
    let mut pm = tiny_skia::Pixmap::new(WIDTH as u32 + 32, s.height().ceil() as u32 + 32).expect("non-empty");
    pm.fill(tiny_skia::Color::from_rgba8(10, 10, 10, 255));
    let frame = s.frame(None).expect("renders");
    pm.draw_pixmap(16, 16, frame.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    pm
}

#[test]
fn goldens() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut failures = Vec::new();
    let mut cases: Vec<_> = std::fs::read_dir(dir.join("cases")).expect("cases dir").map(|e| e.expect("entry").path()).collect();
    cases.sort();
    assert!(cases.len() >= 12, "expected every case, found {}", cases.len());
    for case in cases {
        let name = case.file_stem().expect("file name").to_string_lossy().to_string();
        let pm = render(&std::fs::read_to_string(&case).expect("readable case"));
        let golden = dir.join("golden").join(format!("{name}.png"));
        if update {
            pm.save_png(&golden).expect("golden written");
            continue;
        }
        let Ok(want) = tiny_skia::Pixmap::load_png(&golden) else {
            failures.push(format!("{name}: no golden (run with UPDATE_GOLDEN=1)"));
            continue;
        };
        if (want.width(), want.height()) != (pm.width(), pm.height()) {
            failures.push(format!("{name}: size {}x{} != golden {}x{}", pm.width(), pm.height(), want.width(), want.height()));
            continue;
        }
        // Allow antialiasing noise, not visual change.
        let off = want.data().iter().zip(pm.data()).filter(|(a, b)| a.abs_diff(**b) > 8).count();
        if off > 40 {
            pm.save_png(std::env::temp_dir().join(format!("{name}.actual.png"))).expect("actual written");
            failures.push(format!("{name}: {off} channel values differ"));
        }
    }
    assert!(failures.is_empty(), "golden mismatches:\n{}", failures.join("\n"));
}
