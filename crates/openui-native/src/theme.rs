//! OpenUI's dark tokens from react-ui's `openui-defaults.scss` (oklch converted to
//! hex), with Max's accent. Sizes are CSS pixels.

use crate::text::Weight;

/// A colour token: hex plus alpha (OpenUI's dark tokens are mostly white at some opacity).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub &'static str, pub f64);

impl Color {
    pub fn fill_attr(self) -> String {
        format!(r#"fill="{}" fill-opacity="{}""#, self.0, self.1)
    }
    pub fn stroke_attr(self) -> String {
        format!(r#"stroke="{}" stroke-opacity="{}""#, self.0, self.1)
    }
    pub fn alpha(self, a: f64) -> Color {
        Color(self.0, a)
    }
    /// `rgba(…)` for places that take one colour string (chart themes, icons).
    pub fn css(self) -> String {
        let h = self.0.trim_start_matches('#');
        let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).expect("token colours are #rrggbb");
        format!("rgba({},{},{},{})", c(0), c(2), c(4), self.1)
    }
}

/// Max's pick for `--openui-interactive-accent-default`.
pub const ACCENT: Color = Color("#155dfc", 1.0);
/// `--openui-text-accent-primary`.
pub const ON_ACCENT: Color = Color("#fdfdfd", 1.0);
/// `--openui-foreground`: the card surface.
pub const SURFACE: Color = Color("#171717", 1.0);
/// `--openui-popover-background`.
pub const POPOVER: Color = Color("#262626", 1.0);
pub const SUNK: Color = Color("#fdfdfd", 0.04);
pub const ELEVATED: Color = Color("#fdfdfd", 0.08);
pub const BORDER: Color = Color("#fdfdfd", 0.06);
pub const BORDER_INTERACTIVE: Color = Color("#fdfdfd", 0.12);
pub const TEXT: Color = Color("#fafafa", 1.0);
pub const TEXT_SECONDARY: Color = Color("#fafafa", 0.6);
pub const TEXT_DISABLED: Color = Color("#fafafa", 0.4);
pub const DANGER: Color = Color("#dc2626", 1.0);
pub const TEXT_DANGER: Color = Color("#f87171", 1.0);
pub const ALERT: Color = Color("#ca8a06", 1.0);
pub const TEXT_ALERT: Color = Color("#fde046", 1.0);
pub const SUCCESS: Color = Color("#16a34a", 1.0);
pub const TEXT_SUCCESS: Color = Color("#4ade80", 1.0);
pub const TEXT_INFO: Color = Color("#60a5fa", 1.0);
/// react-ui's default chart palette, accent first.
pub const CHART: [Color; 6] = [
    ACCENT,
    Color("#00bba7", 1.0),
    Color("#fe9a00", 1.0),
    Color("#ad46ff", 1.0),
    Color("#f6339a", 1.0),
    Color("#7ccf00", 1.0),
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
pub const BODY_HEAVY: Type = Type(16.0, 1.5, Weight::Medium);
pub const BODY_SM: Type = Type(14.0, 1.5, Weight::Regular);
pub const BODY_SM_HEAVY: Type = Type(14.0, 1.5, Weight::Medium);
pub const BODY_LG: Type = Type(18.0, 1.5, Weight::Regular);
pub const BODY_LG_HEAVY: Type = Type(18.0, 1.5, Weight::Medium);
pub const LABEL_SM: Type = Type(14.0, 1.25, Weight::Regular);
pub const LABEL_SM_HEAVY: Type = Type(14.0, 1.25, Weight::Medium);
pub const LABEL_XS: Type = Type(12.0, 1.25, Weight::Medium);
pub const HEADING_SM: Type = Type(18.0, 1.4, Weight::SemiBold);
