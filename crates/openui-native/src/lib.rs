//! Native OpenUI: draws OpenUI components in OpenUI's own look from
//! openui-lang parse results, on the Weaver stack (weaver-layout,
//! weaver-charts, weaver-icons, weave-motion), into a tiny-skia pixmap.

pub mod build;
pub mod library;
pub mod motion;
pub mod node;
pub mod surface;
pub mod text;
pub mod theme;

pub use library::library;
pub use surface::{paint_svg, Focus, Key, NoTools, Surface};
