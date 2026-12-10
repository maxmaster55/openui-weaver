# openui-weaver

**A native Rust renderer for [OpenUI Lang](https://github.com/thesysdev/openui).** It parses a model's reply while it streams and draws it as real UI. No browser, no webview, no UI toolkit: every pixel is drawn by the renderer itself, on Wayland and X11.

[![License: Apache-2.0 OR MIT](https://img.shields.io/badge/license-Apache--2.0%20OR%20MIT-blue)](#license)
[![OpenUI Lang spec: 71/71](https://img.shields.io/badge/spec%20fixtures-71%2F71-brightgreen)](#spec-conformance)
[![Components: 62/82](https://img.shields.io/badge/components-62%2F82-yellowgreen)](#components)
[![Rust](https://img.shields.io/badge/rust-stable-orange?logo=rust)](https://rustup.rs)

<p align="center">
  <img src="docs/hero.png" alt="A dashboard drawn by openui-native: KPIs, tags, an area chart, a donut chart, steps and a table" width="720">
</p>

<sub>Rendered headless from [`docs/hero.oui`](docs/hero.oui): `cargo run --release -p openui-native-demo --example render -- docs/hero.oui docs/hero.png 760`.</sub>

## Why

- **Native and small.** The demo is a ~9 MB release binary with ~23 MB peak RSS. The Inter font is bundled, so there is no font or system-package step.
- **Streaming first.** The parser is incremental. Each chunk updates the UI in place; typed input, focus, selected tabs and running animations survive every update.
- **Spec-complete parser.** `openui-lang` passes all 71 OpenUI Lang 1.0 fixture cases from the upstream repo, using the reference runner's comparison rules.

## Streaming

<p align="center">
  <img src="docs/demo.gif" alt="An OpenUI Lang reply streaming into a native surface, then a form being filled and sent" width="560">
</p>

The bundled reply ([`reply.oui`](crates/openui-native-demo/assets/reply.oui)) arrives in 28-byte chunks every 70 ms, about the pace of a fast model. New nodes reveal on a spring and numbers count up. At the end a scripted click types a question and presses **Send**. The GIF is the demo's own headless output (`--gif`), not a screen recording.

## Quick start

Needs a stable Rust toolchain ([rustup](https://rustup.rs)) and a C linker (`cc`). No `pkg-config` or `-dev` packages: the Wayland and X11 libraries are loaded at run time.

```sh
# Install the demo binary
cargo install --git https://github.com/maxmaster55/openui-weaver openui-native-demo
openui-native-demo                    # opens a window and streams the reply
openui-native-demo --gif out.gif      # same run, headless, written to a GIF

# Or from a checkout
git clone https://github.com/maxmaster55/openui-weaver && cd openui-weaver
cargo run --release -p openui-native-demo
cargo test --workspace                # conformance, golden and interaction tests
```

winit picks Wayland when `WAYLAND_DISPLAY` is set and X11 otherwise; `WAYLAND_DISPLAY= openui-native-demo` forces X11. Desktops already ship the run-time libraries. On a minimal Debian/Ubuntu: `sudo apt install libwayland-client0 libwayland-cursor0 libxkbcommon0 libxkbcommon-x11-0 libx11-6 libxcursor1 libxrandr2 libxi6`.

## Use as a library

From [`examples/library.rs`](crates/openui-native-demo/examples/library.rs), which `cargo test --workspace` compiles. Run it with `cargo run --release -p openui-native-demo --example library -- out.png`.

```rust
use openui_lang::parser::StreamParser;
use openui_native::{library, Key, NoTools, Surface};
use tiny_skia::{Pixmap, Transform};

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
    println!("event {} {}", e.kind, e.message); // continue_conversation: send e.message to the model
}
surface.key(Key::Char('a'));

// Draw into any caller-owned buffer (a window, a screenshot, a PNG).
let mut canvas = Pixmap::new(480, surface.height().ceil() as u32).ok_or("empty surface")?;
surface.draw(&mut canvas.as_mut(), Transform::identity(), 1.0)?;
```

Dependencies: `openui-lang` and `openui-native` (git or path) plus `tiny-skia = "0.12"`. To run `Query`, `Mutation` or `@Run` actions, pass a `ToolProvider` instead of `NoTools`. API details: [crates/openui-native/README.md](crates/openui-native/README.md).

## Spec conformance

`cargo test -p openui-lang --test conformance -- --nocapture` runs every case in the upstream `spec/fixtures/1.0` tree; nothing is skipped or `#[ignore]`d. Errors are compared as a multiset, unresolved refs and orphans as sets, and streaming cases both chunk by chunk and as a batch parse. Fixtures are read from a sibling checkout at `../openui`, or from `OPENUI_FIXTURES=/path/to/openui/spec/fixtures/1.0`.

| Category | Pass | Checks |
|---|---:|---|
| grammar | 7/7 | fences, comments, escapes, precedence, member access, round-trip |
| streaming | 4/4 | chunked input equals the batch parse; late fences, truncated escapes |
| entry | 7/7 | root selection |
| evaluation | 9/9 | kinds, ref cycles, operators, builtins, custom functions |
| errors | 12/12 | error codes, statement ids, structural error objects |
| state | 5/5 | `$state` auto-declare, bindings, forms, validation |
| actions | 10/10 | action plans, queries, mutations, custom actions |
| editing | 5/5 | patch merge, delete, GC |
| interactions | 12/12 | `interactions.json` replayed on the runtime: host events, state, tool calls |
| **Total** | **71/71** | 59 program cases + 12 interaction checks |

The fixture folder holds 144 *files* (inputs, expected outputs, chunk lists, READMEs); together they make up these 71 cases.

## Components

`openui-native` draws **62 of the 82** components in react-ui's `openuiLibrary`, the library models are prompted with. Anything else becomes a visible `unsupported: <Name>` box instead of being dropped. Each group has golden-image tests in [`crates/openui-native/tests`](crates/openui-native/tests).

| Group | Components |
|---|---|
| Layout | Stack, Card, CardHeader, Tabs, TabItem, Accordion, AccordionItem, Separator, Steps, StepsItem |
| Text | TextContent, Text, BoldText, IconText, Label, InlineHeader, TextCallout, Callout, MarkDownRenderer, CodeBlock |
| Data | Table, Col, ListBlock, ListItem, Tag, TagBlock, Icon, MetricIndicatorInline, MetricIndicatorWithStrikethrough |
| Charts | BarChart, LineChart, AreaChart, PieChart, RadialChart, HorizontalBarChart, SingleStackedBarChart, Series |
| Forms | Form, FormControl, Input, TextArea, Select, SelectItem, CheckBoxGroup/Item, RadioGroup/Item, SwitchGroup/Item, Slider |
| Actions | Buttons, Button, IconButton |
| Choices, media | Chips, ChipItem, OptionCards, OptionCard, Image, ImageBlock, ImageGallery, ImageText, ImageTextLarge |

| Forms | Charts | Lists |
|:---:|:---:|:---:|
| <img src="crates/openui-native/tests/golden/form.png" alt="Form controls" width="260"> | <img src="crates/openui-native/tests/golden/charts2.png" alt="Area, horizontal bar, stacked bar and radial charts" width="260"> | <img src="crates/openui-native/tests/golden/lists.png" alt="Lists, accordion and icon buttons" width="260"> |

Interactive: buttons and icon buttons run their action plans, tabs switch, accordions open, inputs and text areas take keys with `$binding` write-back, selects open and choose, checkboxes/radios/switches toggle, sliders snap to the nearest step.

## Architecture

```text
model stream ─► openui-lang ─────────────────────► openui-native ──────────────────────► window
  (chunks)      StreamParser  incremental parse     build     component → Node          Wayland / X11
                eval / Env    refs, $state          layout    flexbox (weaver-layout)   winit + softbuffer
                Runtime       actions, forms        paint     Node → SVG → tiny-skia    or PNG / GIF
                merge         edit/patch replies    Surface   update · advance · press · key · draw
```

| Crate | Role |
|---|---|
| [`openui-lang`](crates/openui-lang) | Streaming parser, evaluator, runtime, validation, patch merge. Pure Rust, no UI. |
| [`openui-native`](crates/openui-native/README.md) | Renderer: component library, layout, paint, motion, input, `Surface`, golden tests. |
| [`openui-native-demo`](crates/openui-native-demo) | Demo window, headless GIF mode, `library` and `render` examples. |
| [`weaver-overlay`](crates/weaver-overlay/README.md) | Desktop agent overlay built on the renderer (see below). |

## Built with

- [weave-motion](https://github.com/maxmaster55/weave-motion): critically damped springs for reveals (300 ms) and count-ups (750 ms, no overshoot).
- [weaver-layout](https://github.com/maxmaster55/weaver-layout), [weaver-charts](https://github.com/maxmaster55/weaver-charts), [weaver-icons](https://github.com/maxmaster55/weaver-icons): flexbox layout, chart geometry, icons.
- [resvg / tiny-skia](https://github.com/linebender/resvg) to rasterise, [winit](https://github.com/rust-windowing/winit) + [softbuffer](https://github.com/rust-windowing/softbuffer) for the window, [Inter](https://rsms.me/inter/) (SIL OFL 1.1) bundled.

## Built on it: weaver-overlay

[weaver-overlay](https://github.com/maxmaster55/weaver-overlay) is a desktop agent overlay. A hotkey captures the screen and asks a vision model about it; the answer streams back as OpenUI Lang into a floating card, with `Highlight`/`Arrow`/`Step` anchors pointing at things on screen. It lives in [`crates/weaver-overlay`](crates/weaver-overlay/README.md) and as a standalone repo, and is a separate (Application-track) entry. The renderer submission is `openui-lang` + `openui-native` + the demo.

## Limitations

- **20 components not drawn yet:** Carousel, Modal, DatePicker, EditableTable, EntityList, the Radar and Scatter charts (with ScatterSeries, Point, Slice), and the `*CardBlock`/`*CardItem` composites.
- **Markdown** renders headings, lists and fenced code but drops inline bold and links. Code uses Inter, not a monospace font.
- **Images** are placeholders (frame + alt text); nothing is fetched.
- **Chips and OptionCards** show their default value but are not clickable yet.
- **Text editing** is append and backspace only: no caret movement, selection, IME or clipboard.
- `MetricIndicatorWithStrikethrough` dims the previous value instead of striking it through. `RadialChart` is drawn as a donut.
- The demo ships no `ToolProvider`, so queries and mutations resolve to their defaults.

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your option. Unless you state otherwise, contributions are dual licensed the same way, without additional terms.
