//! Inter, loaded once: the font database usvg draws with, and glyph advances
//! so the panel can wrap text the way it will be drawn.

use std::sync::{Arc, OnceLock};

use resvg::usvg;
use resvg::usvg::fontdb;
use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};

/// OpenUI's typeface (openui-defaults.scss `--openui-text-*`).
pub const FAMILY: &str = "Inter";
/// OpenUI's `-0.01em` letter spacing.
pub const TRACKING_EM: f64 = -0.01;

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
    resolver: usvg::FontdbResolver,
    faces: [(Vec<u8>, u32); 3],
}

/// Loading system fonts takes ~100 ms: once per process. Fails when Inter is
/// not installed, instead of drawing OpenUI in some other font.
pub fn fonts() -> Result<&'static Fonts, String> {
    static FONTS: OnceLock<Result<Fonts, String>> = OnceLock::new();
    FONTS.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn load() -> Result<Fonts, String> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let face = |w: Weight| -> Result<(Vec<u8>, u32), String> {
        let q = fontdb::Query {
            families: &[fontdb::Family::Name(FAMILY)],
            weight: fontdb::Weight(w.css()),
            ..Default::default()
        };
        let id = db.query(&q).ok_or_else(|| {
            format!("the {FAMILY} font is not installed; put Inter-{{Regular,Medium,SemiBold}}.ttf in ~/.local/share/fonts")
        })?;
        let (data, index) = db
            .with_face_data(id, |d, i| (d.to_vec(), i))
            .ok_or("unreadable Inter font file")?;
        let got = db.face(id).map(|f| f.weight.0);
        if got != Some(w.css()) {
            return Err(format!(
                "{FAMILY} weight {} is missing (found {got:?}); install Inter-{w:?}.ttf",
                w.css()
            ));
        }
        Ok((data, index))
    };
    let faces = [
        face(Weight::Regular)?,
        face(Weight::Medium)?,
        face(Weight::SemiBold)?,
    ];
    let db = Arc::new(db);
    Ok(Fonts {
        resolver: usvg::FontdbResolver::new(move || db),
        faces,
    })
}

impl Fonts {
    pub(crate) fn resolver(&self) -> &usvg::FontdbResolver {
        &self.resolver
    }

    /// Per-character advances at `px`, tracking included, as usvg lays them out.
    /// Widths are additive, so callers can accumulate them instead of
    /// re-measuring a growing string.
    fn advances(&self, px: f64, w: Weight) -> impl Fn(char) -> f64 + '_ {
        let (data, index) = &self.faces[w as usize];
        let font = FontRef::from_index(data, *index).expect("checked when loaded");
        let map = font.charmap();
        let metrics = font.glyph_metrics(Size::new(px as f32), LocationRef::default());
        // A glyph Inter lacks (emoji) is drawn from a fallback font; half an
        // em is close enough for wrapping it.
        move |c| f64::from(map.map(c).and_then(|g| metrics.advance_width(g)).unwrap_or(px as f32 * 0.5)) + TRACKING_EM * px
    }

    /// Width of `s` at `px`, tracking included, as usvg lays it out.
    pub fn width(&self, s: &str, px: f64, w: Weight) -> f64 {
        s.chars().map(self.advances(px, w)).sum()
    }

    /// The longest tail of `s` no wider than `max` (a scrolled single-line field).
    pub(crate) fn tail<'s>(&self, s: &'s str, px: f64, w: Weight, max: f64) -> &'s str {
        let advance = self.advances(px, w);
        let mut used = 0.0;
        for (i, c) in s.char_indices().rev() {
            used += advance(c);
            if used > max {
                return &s[i + c.len_utf8()..];
            }
        }
        s
    }

    /// Break `s` into lines no wider than `max`, at spaces; a word longer
    /// than a line is broken between characters. `\n` always breaks.
    pub(crate) fn wrap(&self, s: &str, px: f64, w: Weight, max: f64) -> Vec<String> {
        let advance = self.advances(px, w);
        let space = advance(' ');
        let mut lines = Vec::new();
        for para in s.split('\n') {
            let mut line = String::new();
            let mut used = 0.0;
            for word in para.split_whitespace() {
                let width: f64 = word.chars().map(&advance).sum();
                let gap = if line.is_empty() { 0.0 } else { space };
                if used + gap + width <= max {
                    if !line.is_empty() {
                        line.push(' ');
                    }
                    line.push_str(word);
                    used += gap + width;
                    continue;
                }
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    used = 0.0;
                }
                for c in word.chars() {
                    let a = advance(c);
                    if used + a > max && !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                        used = 0.0;
                    }
                    line.push(c);
                    used += a;
                }
            }
            lines.push(line);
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
    fn long_text_wraps_and_trims_in_linear_time() {
        let f = fonts().unwrap();
        let text = "lorem ipsum dolor sit amet ".repeat(20_000);
        let start = std::time::Instant::now();
        let lines = f.wrap(&text, 14.0, Weight::Regular, 300.0);
        let tail = f.tail(&text, 14.0, Weight::Regular, 300.0);
        // Quadratic re-measuring took minutes at this size; linear is milliseconds.
        assert!(start.elapsed().as_secs() < 5, "took {:?}", start.elapsed());
        assert!(lines.len() > 1000 && lines.iter().all(|l| f.width(l, 14.0, Weight::Regular) <= 300.0 + 1e-6));
        assert_eq!(lines.join(" "), text.trim_end(), "no word dropped");
        assert!(text.ends_with(tail) && f.width(tail, 14.0, Weight::Regular) <= 300.0);
        let longer = &text[text.len() - tail.len() - 1..];
        assert!(f.width(longer, 14.0, Weight::Regular) > 300.0, "the tail is the longest that fits");
        let word = "x".repeat(500);
        assert!(f.wrap(&word, 14.0, Weight::Regular, 50.0).iter().all(|l| !l.is_empty()));
    }
}
