//! Inter, loaded once: the font database usvg draws with, and glyph advances
//! so the panel can wrap text the way it will be drawn. Glyphs Inter lacks
//! (Arabic, emoji) come from a system fallback face picked by [`Fonts`] for
//! both drawing and measuring; those runs are measured shaped (joined
//! Arabic is narrower than its isolated letters).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use resvg::usvg;
use resvg::usvg::fontdb;
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};

/// OpenUI's typeface (openui-defaults.scss `--openui-text-*`).
pub const FAMILY: &str = "Inter";
/// OpenUI's `-0.01em` letter spacing.
pub const TRACKING_EM: f64 = -0.01;

/// System families tried first for a glyph Inter lacks, best first: Noto
/// Sans Arabic matches Inter's plain sans look; Naskh and DejaVu cover
/// systems without it. Any other face with the glyph comes after these.
const FALLBACKS: &[&str] = &["Noto Sans Arabic", "Noto Naskh Arabic", "Noto Sans", "DejaVu Sans"];

/// The Inter weights the panel uses. OpenUI's "medium" is 560; Inter ships
/// 500 and 600 statics, and CSS matching would pick 600 for 560, so ask for
/// 500 to draw what was measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Medium,
    SemiBold,
}

impl Weight {
    pub fn css(self) -> u16 {
        match self {
            Weight::Regular => 400,
            Weight::Medium => 500,
            Weight::SemiBold => 600,
        }
    }
}

pub struct Fonts {
    resolver: Resolver,
    faces: [(Vec<u8>, u32); 3],
}

/// The database plus what fallback lookups learned. Shared by the resolver
/// usvg draws with and by measuring, so both use the same face.
struct Shared {
    db: Arc<fontdb::Database>,
    /// usvg's key for a face: its position in the database.
    keys: HashMap<fontdb::ID, u64>,
    picks: Mutex<HashMap<(char, u16), Option<fontdb::ID>>>,
    loaded: Mutex<HashMap<fontdb::ID, Option<Arc<skrifa::Font>>>>,
}

/// usvg's database resolver, except for the fallback face, which comes
/// from [`FALLBACKS`] at the nearest weight instead of the first face found.
struct Resolver {
    inner: usvg::FontdbResolver,
    shared: Arc<Shared>,
}

/// Loading system fonts takes ~100 ms: once per process. Inter comes from the
/// bundled faces; system fonts stay loaded as the fallback for glyphs Inter
/// lacks (emoji, scripts).
pub fn fonts() -> Result<&'static Fonts, String> {
    static FONTS: OnceLock<Result<Fonts, String>> = OnceLock::new();
    FONTS.get_or_init(load).as_ref().map_err(Clone::clone)
}

/// Inter 4 statics (SIL OFL 1.1, `assets/fonts/OFL.txt`), bundled so the
/// panel needs no font install. ~1.2 MB of binary.
const BUNDLED: [&[u8]; 3] = [
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
];

fn load() -> Result<Fonts, String> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    // A system-installed Inter (maybe another version) would compete with the
    // bundled faces in queries: drop it so drawing matches measuring.
    let system_inter: Vec<_> = db
        .faces()
        .filter(|f| f.families.iter().any(|(n, _)| n == FAMILY))
        .map(|f| f.id)
        .collect();
    for id in system_inter {
        db.remove_face(id);
    }
    for data in BUNDLED {
        db.load_font_data(data.to_vec());
    }
    let face = |w: Weight| -> Result<(Vec<u8>, u32), String> {
        let q = fontdb::Query {
            families: &[fontdb::Family::Name(FAMILY)],
            weight: fontdb::Weight(w.css()),
            ..Default::default()
        };
        let id = db.query(&q).ok_or_else(|| format!("the bundled {FAMILY} font did not load"))?;
        let (data, index) = db
            .with_face_data(id, |d, i| (d.to_vec(), i))
            .ok_or("unreadable Inter font data")?;
        let got = db.face(id).map(|f| f.weight.0);
        if got != Some(w.css()) {
            return Err(format!("bundled {FAMILY} weight {} is missing (found {got:?})", w.css()));
        }
        Ok((data, index))
    };
    let faces = [
        face(Weight::Regular)?,
        face(Weight::Medium)?,
        face(Weight::SemiBold)?,
    ];
    let db = Arc::new(db);
    let keys = db.faces().enumerate().map(|(i, f)| (f.id, i as u64)).collect();
    let shared = Arc::new(Shared { db: db.clone(), keys, picks: Mutex::default(), loaded: Mutex::default() });
    Ok(Fonts {
        resolver: Resolver { inner: usvg::FontdbResolver::new(move || db), shared },
        faces,
    })
}

/// Format characters (bidi marks and isolates, joiners) draw nothing and
/// take no room; they never need a face.
fn invisible(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// True when the first strongly directional character of `s` is
/// right-to-left (Arabic, Hebrew…): the line reads, aligns and puts its
/// caret from the right.
pub fn rtl(s: &str) -> bool {
    use unicode_bidi::BidiClass::{AL, L, R};
    s.chars()
        .map(unicode_bidi::bidi_class)
        .find(|c| matches!(c, L | R | AL))
        .is_some_and(|c| c != L)
}

/// One direction run of a [`Line`], positioned from the line's left edge.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The run's characters in logical order, format characters removed
    /// (the bidi they asked for is already applied).
    pub text: String,
    pub x: f64,
    pub width: f64,
    pub rtl: bool,
}

/// A line reordered for display (UAX #9): its runs left to right.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub runs: Vec<Run>,
    pub width: f64,
    /// The paragraph direction: the line aligns and starts from the right.
    pub rtl: bool,
    /// Where a caret after the last logical character goes, from the left
    /// edge: the trailing side of that character, which for a right-to-left
    /// one is its left side.
    pub end: f64,
    /// That character reads right to left: the caret sits left of `end`.
    pub end_rtl: bool,
}

/// Right-to-left and left-to-right marks: a wrapped line of a paragraph
/// keeps the paragraph's direction even when it starts with the other script.
const RLM: char = '\u{200f}';
const LRM: char = '\u{200e}';

impl Shared {
    fn has(&self, id: fontdb::ID, c: char) -> bool {
        self.db
            .with_face_data(id, |d, i| FontRef::from_index(d, i).ok().and_then(|f| f.charmap().map(c)))
            .flatten()
            .is_some()
    }

    /// The face that draws `c` when Inter can't, near `weight`.
    fn pick(&self, c: char, weight: u16) -> Option<fontdb::ID> {
        let mut picks = self.picks.lock().expect("font cache lock");
        if let Some(p) = picks.get(&(c, weight)) {
            return *p;
        }
        let nearest = |faces: &mut dyn Iterator<Item = &fontdb::FaceInfo>| {
            faces
                .filter(|f| self.has(f.id, c))
                .min_by_key(|f| (f.style != fontdb::Style::Normal, (i32::from(f.weight.0) - i32::from(weight)).abs()))
                .map(|f| f.id)
        };
        let named = |f: &fontdb::FaceInfo, name: &str| f.families.iter().any(|(n, _)| n == name);
        let pick = FALLBACKS
            .iter()
            .find_map(|fam| nearest(&mut self.db.faces().filter(|f| named(f, fam))))
            .or_else(|| nearest(&mut self.db.faces().filter(|f| !named(f, FAMILY))));
        picks.insert((c, weight), pick);
        pick
    }

    fn font(&self, id: fontdb::ID) -> Option<Arc<skrifa::Font>> {
        let mut loaded = self.loaded.lock().expect("font cache lock");
        loaded
            .entry(id)
            .or_insert_with(|| {
                let (data, index) = self.db.with_face_data(id, |d, i| (d.to_vec(), i))?;
                skrifa::Font::new(data, index).map(Arc::new)
            })
            .clone()
    }

    /// Advance of `s` shaped in face `id`, at `px`.
    fn shaped(&self, id: fontdb::ID, s: &str, px: f64) -> f64 {
        let Some(font) = self.font(id) else { return 0.5 * px * s.chars().count() as f64 };
        let upem = f64::from(font.metrics().units_per_em.max(1));
        let shaper = harfrust::ShaperFont::new(&font);
        let mut buffer = harfrust::Buffer::new();
        buffer.push_str(s);
        buffer.guess_segment_properties();
        if harfrust::shape(&shaper, &mut buffer, harfrust::ShapeOptions::new()).is_err() {
            return 0.5 * px * s.chars().count() as f64;
        }
        let units: i32 = buffer.glyph_positions().iter().map(|p| p.x_advance).sum();
        f64::from(units) * px / upem
    }
}

impl usvg::FontResolver for Resolver {
    fn select_font(&self, font: &usvg::Font) -> Option<usvg::FontKey> {
        self.inner.select_font(font)
    }

    fn select_fallback(&self, c: char, font: &usvg::Font, used: &[usvg::FontKey]) -> Option<usvg::FontKey> {
        if invisible(c) {
            return None;
        }
        let id = self.shared.pick(c, font.weight())?;
        let key = usvg::FontKey(*self.shared.keys.get(&id)?);
        (!used.contains(&key)).then_some(key)
    }

    fn load(&self, key: usvg::FontKey) -> Option<usvg::FontData> {
        self.inner.load(key)
    }
}

impl Fonts {
    pub(crate) fn resolver(&self) -> &dyn usvg::FontResolver {
        &self.resolver
    }

    /// Per-character advances at `px`, tracking included, as usvg lays them
    /// out; `None` for a character Inter lacks (it needs [`Fonts::width`]).
    /// Widths of Inter text are additive, so callers can accumulate them
    /// instead of re-measuring a growing string.
    fn advances(&self, px: f64, w: Weight) -> impl Fn(char) -> Option<f64> + '_ {
        let (data, index) = &self.faces[w as usize];
        let font = FontRef::from_index(data, *index).expect("checked when loaded");
        let map = font.charmap();
        let metrics = font.glyph_metrics(Size::new(px as f32), LocationRef::default());
        move |c| match map.map(c) {
            _ if invisible(c) => Some(0.0),
            Some(g) => Some(f64::from(metrics.advance_width(g).unwrap_or(px as f32 * 0.5)) + TRACKING_EM * px),
            None => None,
        }
    }

    /// Width of `s` at `px` as usvg lays it out: Inter's advances with
    /// tracking, and runs Inter lacks shaped in their fallback face
    /// (cursive scripts get no tracking, as in usvg).
    pub fn width(&self, s: &str, px: f64, w: Weight) -> f64 {
        let advance = self.advances(px, w);
        let mut total = 0.0;
        let mut run = String::new();
        let mut run_face = None;
        let shared = &self.resolver.shared;
        let flush = |run: &mut String, face: Option<fontdb::ID>, total: &mut f64| {
            if let (false, Some(id)) = (run.is_empty(), face) {
                *total += shared.shaped(id, run, px);
            } else if !run.is_empty() {
                // No face on this system has it: usvg draws nothing there.
                *total += 0.5 * px * run.chars().count() as f64;
            }
            run.clear();
        };
        for c in s.chars() {
            match advance(c) {
                Some(a) => {
                    flush(&mut run, run_face, &mut total);
                    total += a;
                }
                None => {
                    let face = shared.pick(c, w.css());
                    if face != run_face {
                        flush(&mut run, run_face, &mut total);
                        run_face = face;
                    }
                    run.push(c);
                }
            }
        }
        flush(&mut run, run_face, &mut total);
        total
    }

    /// `line` (no `\n`) reordered into direction runs, each measured as it
    /// is drawn. The paragraph direction is [`rtl`] of the line.
    pub fn line(&self, line: &str, px: f64, w: Weight) -> Line {
        use unicode_bidi::{BidiInfo, Level};
        let para_rtl = rtl(line);
        let level = if para_rtl { Level::rtl() } else { Level::ltr() };
        let info = BidiInfo::new(line, Some(level));
        let mut runs = Vec::new();
        let mut x = 0.0;
        let mut end = None;
        let last = line.char_indices().filter(|(_, c)| !invisible(*c)).map(|(i, _)| i).next_back();
        if let Some(para) = info.paragraphs.first() {
            let (levels, visual) = info.visual_runs(para, para.range.clone());
            for range in visual {
                let run_rtl = levels[range.start].is_rtl();
                let text: String = line[range.clone()].chars().filter(|c| !invisible(*c)).collect();
                let width = self.width(&text, px, w);
                if last.is_some_and(|i| range.contains(&i)) {
                    end = Some((if run_rtl { x } else { x + width }, run_rtl));
                }
                if !text.is_empty() {
                    runs.push(Run { text, x, width, rtl: run_rtl });
                }
                x += width;
            }
        }
        // Nothing visible yet: the caret waits where the first letter will go.
        let (end, end_rtl) = end.unwrap_or((if para_rtl { x } else { 0.0 }, para_rtl));
        Line { runs, width: x, rtl: para_rtl, end, end_rtl }
    }

    /// Break `s` into lines no wider than `max`, at spaces; a word longer
    /// than a line is broken between characters. `\n` always breaks. Lines
    /// keep their paragraph's direction (see [`Fonts::line`]).
    pub(crate) fn wrap(&self, s: &str, px: f64, w: Weight, max: f64) -> Vec<String> {
        let advance = self.advances(px, w);
        let width = |t: &str| -> f64 {
            t.chars().map(&advance).sum::<Option<f64>>().unwrap_or_else(|| self.width(t, px, w))
        };
        let space = width(" ");
        let mut lines = Vec::new();
        for para in s.split('\n') {
            let first = lines.len();
            let mut line = String::new();
            let mut used = 0.0;
            for word in para.split_whitespace() {
                let wide = width(word);
                let gap = if line.is_empty() { 0.0 } else { space };
                if used + gap + wide <= max {
                    if !line.is_empty() {
                        line.push(' ');
                    }
                    line.push_str(word);
                    used += gap + wide;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    used = 0.0;
                }
                for c in word.chars() {
                    let a = advance(c).unwrap_or_else(|| self.width(&c.to_string(), px, w));
                    if used + a > max && !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                        used = 0.0;
                    }
                    line.push(c);
                    used += a;
                }
            }
            lines.push(line);
            let para_rtl = rtl(para);
            for l in &mut lines[first..] {
                if rtl(l) != para_rtl {
                    l.insert(0, if para_rtl { RLM } else { LRM });
                }
            }
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_and_wraps_with_inter() {
        let f = fonts().unwrap();
        let narrow = f.width("iii", 16.0, Weight::Regular);
        let wide = f.width("WWW", 16.0, Weight::Regular);
        assert!(narrow > 0.0 && wide > 2.0 * narrow, "{narrow} {wide}");
        assert!(f.width("Bold", 16.0, Weight::SemiBold) > f.width("Bold", 16.0, Weight::Regular));
        let lines = f.wrap(
            "open the settings and pick a network\nthen join",
            16.0,
            Weight::Regular,
            120.0,
        );
        assert!(lines.len() >= 4, "{lines:?}");
        assert_eq!(lines.last().map(String::as_str), Some("then join"));
        assert!(lines
            .iter()
            .all(|l| f.width(l, 16.0, Weight::Regular) <= 120.0));
    }

    #[test]
    fn direction_follows_the_first_strong_letter() {
        assert!(rtl("ما هو الطقس؟ weather"));
        assert!(rtl("  123 שלום"));
        assert!(!rtl("weather في القاهرة"));
        assert!(!rtl("123 ..."));
    }

    #[test]
    fn arabic_is_measured_shaped_in_a_fallback_face() {
        let f = fonts().unwrap();
        let shared = &f.resolver.shared;
        let face = shared.pick('م', Weight::Regular.css()).expect("an Arabic-capable system font (fonts-noto-core or fonts-dejavu)");
        let family = &shared.db.face(face).unwrap().families[0].0;
        assert!(FALLBACKS.contains(&family.as_str()), "{family}");
        // Joined letters are narrower than the same letters drawn apart.
        let word = "القاهرة";
        let joined = f.width(word, 16.0, Weight::Regular);
        let apart: f64 = word.chars().map(|c| f.width(&c.to_string(), 16.0, Weight::Regular)).sum();
        assert!(joined > 20.0 && joined < apart, "{joined} vs {apart}");
        // Mixed text is the sum of its runs; format characters take no room.
        let mixed = f.width("Cairo القاهرة", 16.0, Weight::Regular);
        assert!((mixed - f.width("Cairo ", 16.0, Weight::Regular) - joined).abs() < 0.01);
        assert_eq!(f.width("\u{2067}\u{2069}", 16.0, Weight::Regular), 0.0);
        let lines = f.wrap("ما هو الطقس في القاهرة اليوم", 16.0, Weight::Regular, 90.0);
        assert!(lines.len() > 1 && lines.iter().all(|l| f.width(l, 16.0, Weight::Regular) <= 90.0), "{lines:?}");
    }

    #[test]
    fn mixed_lines_are_reordered_and_wrapped_lines_keep_their_direction() {
        let f = fonts().unwrap();
        let w = Weight::Regular;
        let line = f.line("اكتب كلمة السر لـ sudo من فضلك", 16.0, w);
        assert!(line.rtl);
        let order: Vec<&str> = line.runs.iter().map(|r| r.text.trim()).collect();
        assert_eq!(order, ["من فضلك", "sudo", "اكتب كلمة السر لـ"], "left to right");
        assert!(line.runs.windows(2).all(|p| (p[0].x + p[0].width - p[1].x).abs() < 1e-9));
        // The last letter reads right to left, so the caret goes on its left.
        assert!(line.end_rtl && line.end.abs() < 1e-9, "{line:?}");
        let latin = f.line("hello world", 16.0, w);
        assert!(!latin.rtl && !latin.end_rtl && (latin.end - latin.width).abs() < 1e-9);
        let ends_latin = f.line("كلمة sudo", 16.0, w);
        assert!(!ends_latin.end_rtl && (ends_latin.end - ends_latin.runs[0].width).abs() < 1e-9, "{ends_latin:?}");
        // A wrapped line that starts with a Latin word stays right to left.
        let lines = f.wrap("كلمة السر sudo password please", 16.0, w, 80.0);
        assert!(lines.len() > 1 && lines.iter().all(|l| rtl(l)), "{lines:?}");
        assert!(lines.iter().all(|l| f.width(l, 16.0, w) <= 80.0), "{lines:?}");
    }

    #[test]
    fn long_text_wraps_in_linear_time() {
        let f = fonts().unwrap();
        let text = "lorem ipsum dolor sit amet ".repeat(20_000);
        let start = std::time::Instant::now();
        let lines = f.wrap(&text, 14.0, Weight::Regular, 300.0);
        // Quadratic re-measuring took minutes at this size; linear is milliseconds.
        assert!(start.elapsed().as_secs() < 5, "took {:?}", start.elapsed());
        assert!(lines.len() > 1000 && lines.iter().all(|l| f.width(l, 14.0, Weight::Regular) <= 300.0 + 1e-6));
        assert_eq!(lines.join(" "), text.trim_end(), "no word dropped");
        let word = "x".repeat(500);
        assert!(f.wrap(&word, 14.0, Weight::Regular, 50.0).iter().all(|l| !l.is_empty()));
    }
}
