//! Native OpenUI: draws OpenUI components in OpenUI's own look from
//! openui-lang parse results, on the Weaver stack (weaver-layout,
//! weaver-charts, weaver-icons, weave-motion), into a tiny-skia pixmap.

mod build;
mod canvas;
pub mod library;
pub mod motion;
mod node;
mod surface;
pub mod text;
pub mod theme;

pub use library::library;
pub use node::{esc, Field, Hit};
pub use surface::{paint_svg, Focus, Key, NoTools, Surface};
