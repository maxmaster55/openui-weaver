//! OpenUI's dark tokens from react-ui's `openui-defaults.scss` (oklch converted to
//! hex), with Max's accent, and their light counterparts. Sizes are CSS pixels.
//!
//! Code names the dark tokens; [`with_light`] makes every colour written out
//! inside it resolve part or all of the way to its light token, so a host can
//! switch (and cross-fade) the scheme without rebuilding with other constants.

use std::cell::Cell;
use std::fmt::{self, Display};

use crate::text::Weight;

/// A colour token: RGB plus alpha (OpenUI's dark tokens are mostly white at some opacity).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color([u8; 3], f64);

const fn nibble(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        _ => panic!("token colours are lowercase #rrggbb"),
    }
}

/// Parsed at compile time, so a bad token fails the build, not a frame.
const fn hex(s: &str, alpha: f64) -> Color {
    let b = s.as_bytes();
    assert!(b.len() == 7 && b[0] == b'#', "token colours are #rrggbb");
    Color([nibble(b[1]) << 4 | nibble(b[2]), nibble(b[3]) << 4 | nibble(b[4]), nibble(b[5]) << 4 | nibble(b[6])], alpha)
}

impl Color {
    /// This colour as the current [`with_light`] scheme shows it.
    pub fn resolved(self) -> Color {
        let t = LIGHT.get();
        match LIGHT_OF.iter().find(|(dark, _)| *dark == self) {
            Some((_, light)) if t > 0.0 => {
                let mix = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8;
                let ([r0, g0, b0], [r1, g1, b1]) = (self.0, light.0);
                Color([mix(r0, r1), mix(g0, g1), mix(b0, b1)], self.1 + (light.1 - self.1) * t)
            }
            _ => self,
        }
    }
    pub fn rgb(self) -> [u8; 3] {
        self.0
    }
    pub fn opacity(self) -> f64 {
        self.1
    }
    /// `#rrggbb`, alpha left out.
    pub fn hex(self) -> impl Display {
        let [r, g, b] = self.resolved().0;
        DisplayFn(move |f: &mut fmt::Formatter<'_>| write!(f, "#{r:02x}{g:02x}{b:02x}"))
    }
    /// `fill="…" fill-opacity="…"`, written straight into the SVG.
    pub fn fill_attr(self) -> impl Display {
        let c = self.resolved();
        DisplayFn(move |f: &mut fmt::Formatter<'_>| write!(f, r#"fill="{}" fill-opacity="{}""#, c.hex(), c.1))
    }
    /// `stroke="…" stroke-opacity="…"`.
    pub fn stroke_attr(self) -> impl Display {
        let c = self.resolved();
        DisplayFn(move |f: &mut fmt::Formatter<'_>| write!(f, r#"stroke="{}" stroke-opacity="{}""#, c.hex(), c.1))
    }
    pub fn alpha(self, a: f64) -> Color {
        Color(self.0, a)
    }
    /// `rgba(…)` for places that take one colour string (chart themes, icons).
    pub fn css(self) -> String {
        let Color([r, g, b], a) = self.resolved();
        format!("rgba({r},{g},{b},{a})")
    }
}

struct DisplayFn<F>(F);

impl<F: Fn(&mut fmt::Formatter<'_>) -> fmt::Result> Display for DisplayFn<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (self.0)(f)
    }
}

/// Max's pick for `--openui-interactive-accent-default`.
pub const ACCENT: Color = hex("#155dfc", 1.0);
/// `--openui-text-accent-primary`.
pub const ON_ACCENT: Color = hex("#fdfdfd", 1.0);
/// `--openui-foreground`: the card surface. Slightly see-through so the
/// window behind the overlay still shows; text on it stays opaque.
pub const SURFACE: Color = hex("#171717", 0.9);
/// `--openui-popover-background`.
pub const POPOVER: Color = hex("#262626", 1.0);
pub const SUNK: Color = hex("#fdfdfd", 0.04);
pub const ELEVATED: Color = hex("#fdfdfd", 0.08);
pub const BORDER: Color = hex("#fdfdfd", 0.06);
pub const BORDER_INTERACTIVE: Color = hex("#fdfdfd", 0.12);
/// A focused field's border: a touch stronger than at rest, never the accent.
pub const BORDER_FOCUSED: Color = hex("#fdfdfd", 0.2);
pub const TEXT: Color = hex("#fafafa", 1.0);
pub const TEXT_SECONDARY: Color = hex("#fafafa", 0.6);
pub const TEXT_DISABLED: Color = hex("#fafafa", 0.4);
pub const DANGER: Color = hex("#dc2626", 1.0);
pub const TEXT_DANGER: Color = hex("#f87171", 1.0);
pub const ALERT: Color = hex("#ca8a06", 1.0);
pub const TEXT_ALERT: Color = hex("#fde046", 1.0);
pub const SUCCESS: Color = hex("#16a34a", 1.0);
pub const TEXT_SUCCESS: Color = hex("#4ade80", 1.0);
pub const TEXT_INFO: Color = hex("#60a5fa", 1.0);
/// Each dark token and its light-theme value (`openui-defaults.scss` `:root`).
/// Tokens missing here (accent, chart, tinted backgrounds) are the same in both.
const LIGHT_OF: [(Color, Color); 14] = [
    (SURFACE, hex("#fdfdfd", 0.9)),
    (POPOVER, hex("#fdfdfd", 1.0)),
    (SUNK, hex("#030303", 0.04)),
    (ELEVATED, hex("#030303", 0.08)),
    (BORDER, hex("#030303", 0.06)),
    (BORDER_INTERACTIVE, hex("#030303", 0.12)),
    (BORDER_FOCUSED, hex("#030303", 0.2)),
    (TEXT, hex("#030303", 1.0)),
    (TEXT_SECONDARY, hex("#030303", 0.6)),
    (TEXT_DISABLED, hex("#030303", 0.4)),
    (TEXT_DANGER, hex("#b91c1c", 1.0)),
    (TEXT_ALERT, hex("#854d0f", 1.0)),
    (TEXT_SUCCESS, hex("#166534", 1.0)),
    (TEXT_INFO, hex("#1e40af", 1.0)),
];

thread_local! {
    /// 0 = dark tokens, 1 = light; between while cross-fading.
    static LIGHT: Cell<f64> = const { Cell::new(0.0) };
}

/// Run `f` with every colour written out resolved `light` of the way from
/// the dark (0) to the light (1) scheme.
pub fn with_light<R>(light: f64, f: impl FnOnce() -> R) -> R {
    struct Restore(f64);
    impl Drop for Restore {
        fn drop(&mut self) {
            LIGHT.set(self.0);
        }
    }
    let _restore = Restore(LIGHT.replace(light.clamp(0.0, 1.0)));
    f()
}

/// Which token set suits what is behind the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Dark,
    Light,
}

impl Scheme {
    /// Light tokens over a bright backdrop (average relative luminance above
    /// one half), dark tokens otherwise.
    pub fn behind(luminance: f64) -> Scheme {
        if luminance > 0.5 {
            Scheme::Light
        } else {
            Scheme::Dark
        }
    }
    /// The [`with_light`] value that shows this scheme.
    pub fn light(self) -> f64 {
        match self {
            Scheme::Dark => 0.0,
            Scheme::Light => 1.0,
        }
    }
}

/// WCAG relative luminance of an sRGB colour (0 black … 1 white).
pub fn relative_luminance([r, g, b]: [u8; 3]) -> f64 {
    let lin = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// WCAG contrast ratio between two relative luminances (1 … 21).
pub fn contrast_ratio(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// react-ui's default chart palette, accent first.
pub const CHART: [Color; 6] = [
    ACCENT,
    hex("#00bba7", 1.0),
    hex("#fe9a00", 1.0),
    hex("#ad46ff", 1.0),
    hex("#f6339a", 1.0),
    hex("#7ccf00", 1.0),
];

// --openui-space-*
pub const SPACE_3XS: f64 = 2.0;
pub const SPACE_2XS: f64 = 4.0;
pub const SPACE_XS: f64 = 6.0;
pub const SPACE_S: f64 = 8.0;
pub const SPACE_M: f64 = 12.0;
pub const SPACE_L: f64 = 18.0;
pub const SPACE_XL: f64 = 24.0;
pub const SPACE_2XL: f64 = 36.0;
// --openui-radius-*
pub const RADIUS_S: f64 = 4.0;
pub const RADIUS_M: f64 = 8.0;
pub const RADIUS_L: f64 = 10.0;
pub const RADIUS_3XL: f64 = 16.0;
pub const RADIUS_FULL: f64 = 999.0;

/// One OpenUI type style: size, line height (multiple), weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type(pub f64, pub f64, pub Weight);

impl Type {
    pub fn line(self) -> f64 {
        (self.0 * self.1).round()
    }
}

pub const BODY: Type = Type(16.0, 1.5, Weight::Regular);
pub const BODY_SM: Type = Type(14.0, 1.5, Weight::Regular);
pub const BODY_SM_HEAVY: Type = Type(14.0, 1.5, Weight::Medium);
pub const BODY_LG: Type = Type(18.0, 1.5, Weight::Regular);
pub const BODY_LG_HEAVY: Type = Type(18.0, 1.5, Weight::Medium);
pub const LABEL_SM: Type = Type(14.0, 1.25, Weight::Regular);
pub const LABEL_SM_HEAVY: Type = Type(14.0, 1.25, Weight::Medium);
pub const LABEL_XS: Type = Type(12.0, 1.25, Weight::Medium);
pub const HEADING_SM: Type = Type(18.0, 1.4, Weight::SemiBold);

#[cfg(test)]
mod tests {
    use super::*;

    /// `top` (straight alpha) over opaque `under`.
    fn over(top: Color, under: [u8; 3]) -> [u8; 3] {
        let a = top.opacity();
        let mix = |t: u8, u: u8| (f64::from(t) * a + f64::from(u) * (1.0 - a)).round() as u8;
        let ([tr, tg, tb], [ur, ug, ub]) = (top.rgb(), under);
        [mix(tr, ur), mix(tg, ug), mix(tb, ub)]
    }

    #[test]
    fn bright_backdrops_get_the_light_scheme() {
        assert_eq!(Scheme::behind(relative_luminance([255, 255, 255])), Scheme::Light);
        assert_eq!(Scheme::behind(relative_luminance([240, 240, 235])), Scheme::Light);
        assert_eq!(Scheme::behind(relative_luminance([0, 0, 0])), Scheme::Dark);
        assert_eq!(Scheme::behind(relative_luminance([40, 60, 90])), Scheme::Dark);
        // Mid grey (#808080) is ~0.22: still dark.
        assert_eq!(Scheme::behind(relative_luminance([128, 128, 128])), Scheme::Dark);
    }

    #[test]
    fn card_surface_is_translucent_in_both_schemes_and_text_is_opaque() {
        for scheme in [Scheme::Dark, Scheme::Light] {
            with_light(scheme.light(), || {
                assert!(SURFACE.resolved().opacity() < 1.0 && SURFACE.resolved().opacity() >= 0.85, "{scheme:?}");
                assert_eq!(TEXT.resolved().opacity(), 1.0, "{scheme:?}");
            });
        }
    }

    #[test]
    fn text_contrast_is_at_least_4_5_in_both_schemes_over_any_backdrop() {
        // The surface lets 10% of the screen through: check against the worst screen behind it.
        for scheme in [Scheme::Dark, Scheme::Light] {
            with_light(scheme.light(), || {
                let text = relative_luminance(TEXT.resolved().rgb());
                for behind in [[0, 0, 0], [255, 255, 255]] {
                    let surface = relative_luminance(over(SURFACE.resolved(), behind));
                    let ratio = contrast_ratio(text, surface);
                    assert!(ratio >= 4.5, "{scheme:?} over {behind:?}: {ratio:.2}");
                }
            });
        }
    }

    #[test]
    fn accent_is_the_same_in_both_schemes_and_the_scope_restores() {
        let dark = ACCENT.hex().to_string();
        let light = with_light(1.0, || ACCENT.hex().to_string());
        assert_eq!((dark.as_str(), light.as_str()), ("#155dfc", "#155dfc"));
        assert_eq!(with_light(1.0, || TEXT.hex().to_string()), "#030303");
        assert_eq!(TEXT.hex().to_string(), "#fafafa");
        assert_eq!(with_light(0.5, || TEXT.resolved().rgb()), [127, 127, 127]);
    }
}
