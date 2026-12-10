//! OpenUI's dark tokens from react-ui's `openui-defaults.scss` (oklch converted to
//! hex), with Max's accent. Sizes are CSS pixels.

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
    /// `#rrggbb`, alpha left out.
    pub fn hex(self) -> impl Display {
        let [r, g, b] = self.0;
        DisplayFn(move |f: &mut fmt::Formatter<'_>| write!(f, "#{r:02x}{g:02x}{b:02x}"))
    }
    /// `fill="…" fill-opacity="…"`, written straight into the SVG.
    pub fn fill_attr(self) -> impl Display {
        DisplayFn(move |f: &mut fmt::Formatter<'_>| write!(f, r#"fill="{}" fill-opacity="{}""#, self.hex(), self.1))
    }
    /// `stroke="…" stroke-opacity="…"`.
    pub fn stroke_attr(self) -> impl Display {
        DisplayFn(move |f: &mut fmt::Formatter<'_>| write!(f, r#"stroke="{}" stroke-opacity="{}""#, self.hex(), self.1))
    }
    pub fn alpha(self, a: f64) -> Color {
        Color(self.0, a)
    }
    /// `rgba(…)` for places that take one colour string (chart themes, icons).
    pub fn css(self) -> String {
        let [r, g, b] = self.0;
        format!("rgba({r},{g},{b},{})", self.1)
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
/// `--openui-foreground`: the card surface.
pub const SURFACE: Color = hex("#171717", 1.0);
/// `--openui-popover-background`.
pub const POPOVER: Color = hex("#262626", 1.0);
pub const SUNK: Color = hex("#fdfdfd", 0.04);
pub const ELEVATED: Color = hex("#fdfdfd", 0.08);
pub const BORDER: Color = hex("#fdfdfd", 0.06);
pub const BORDER_INTERACTIVE: Color = hex("#fdfdfd", 0.12);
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
