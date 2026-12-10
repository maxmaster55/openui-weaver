# openui-weaver

**OpenUI Lang, rendered natively in Rust.** openui-weaver reads [OpenUI Lang](https://github.com/thesysdev/openui) replies from a model while they stream in and draws them as real native UI. There is no browser, webview or JavaScript. A streaming parser and evaluator (`openui-lang`) feed a renderer (`openui-native`) that lays out with flexbox, rasterises with tiny-skia, and runs springs for reveals and count-ups. The demo window is plain winit + softbuffer. It runs on Wayland and on X11, the release binary is 9 MB, and peak RAM is about 23 MB. The parser passes every OpenUI Lang 1.0 spec fixture (71/71).

<!-- TODO(Max): replace with the recorded demo video / GIF (see docs/demo-video.md). -->
![demo: a reply streaming into a native window](docs/demo.gif)

> Render the GIF yourself with `cargo run --release -p openui-native-demo -- --gif docs/demo.gif`. It needs no display.

## Requirements

- **Rust:** a stable toolchain via [rustup](https://rustup.rs). There is no `rust-toolchain` file and no declared MSRV. The project is tested with rustc 1.100.0 and uses edition 2021.
- **A C linker:** `cc`, from `build-essential` or `gcc`, which rustc uses to link. No `pkg-config` and no `-dev` headers are needed. winit is built with `wayland-dlopen`, and X11 goes through `x11-dl`, so the display libraries are loaded at run time.
- **Run-time display libraries.** Every desktop already has these.
  - Wayland: `libwayland-client`, `libwayland-cursor`, `libxkbcommon`.
  - X11: `libX11`, `libXcursor`, `libXrandr`, `libXi`, `libxkbcommon-x11`.
  - Debian/Ubuntu: `sudo apt install libwayland-client0 libwayland-cursor0 libxkbcommon0 libxkbcommon-x11-0 libx11-6 libxcursor1 libxrandr2 libxi6`.
- **No font step.** Inter Regular/Medium/SemiBold (SIL OFL 1.1, `crates/openui-native/assets/fonts/OFL.txt`) is bundled into the binary (~1.2 MB). System fonts are still loaded as the fallback for glyphs Inter lacks (emoji, other scripts).

## Install and run

```sh
git clone https://github.com/maxmaster55/openui-weaver
cd openui-weaver
cargo run --release -p openui-native-demo
```

A window opens and `crates/openui-native-demo/assets/reply.oui` streams into it in 28-byte chunks every 70 ms, which is roughly the pace of a fast model. You can click buttons, type into inputs and press Send. winit picks Wayland when `WAYLAND_DISPLAY` is set and X11 otherwise. To force X11 on a Wayland session, run it with `WAYLAND_DISPLAY=`.

The other entry points:

```sh
cargo run --release -p openui-native-demo -- --gif out.gif                # same run, headless, to a GIF
cargo run --release -p openui-native-demo --example library -- out.png   # the library snippet below
cargo test --workspace                                                    # conformance + golden + interaction tests
```

## Use it as a library

This is the code in [`crates/openui-native-demo/examples/library.rs`](crates/openui-native-demo/examples/library.rs). It is built by `cargo test --workspace`, so it keeps compiling.

```rust
use openui_lang::parser::StreamParser;
use openui_native::{library, Key, NoTools, Surface};
use tiny_skia::{Pixmap, Transform};

// The first chunk mounts the surface; every later chunk updates it in place.
let mut parser = StreamParser::new(library());
let mut surface = Surface::new(library(), parser.push(chunks[0], false), 480.0, Box::new(NoTools), true)?;
for (i, chunk) in chunks.iter().enumerate().skip(1) {
    surface.update(parser.push(chunk, i + 1 == chunks.len())); // input and running springs survive
    surface.advance(1.0 / 60.0);
}
while surface.advance(1.0 / 60.0) {} // let reveals and count-ups settle

for e in surface.press(x, y) { /* e.kind == "continue_conversation" → send e.message to the model */ }
surface.key(Key::Char('a'));         // typed into the focused Input/TextArea

// Draw into any caller-owned buffer: a window (softbuffer), a screenshot, a PNG.
let mut canvas = Pixmap::new(480, surface.height().ceil() as u32).ok_or("empty surface")?;
surface.draw(&mut canvas.as_mut(), Transform::identity(), 1.0)?;
```

Dependencies: `openui-lang` and `openui-native` (path or git), plus `tiny-skia = "0.12"`. To run actions such as `Query`, `Mutation` or `@Run`, pass a `ToolProvider` instead of `NoTools`. The full API is in [crates/openui-native/README.md](crates/openui-native/README.md).

## Spec coverage

`cargo test -p openui-lang --test conformance -- --nocapture` runs the OpenUI Lang 1.0 fixtures from the upstream repo (`spec/fixtures/1.0`). It uses the same comparison rules as the reference TypeScript runner: errors as a multiset, unresolved and orphans as sets, and streaming cases checked both chunk-by-chunk and as a batch parse.

By default the fixtures are read from a sibling checkout at `../openui`. To point elsewhere, set `OPENUI_FIXTURES=/path/to/openui/spec/fixtures/1.0`.

| Area | Cases | Pass | What it checks |
|---|---:|---:|---|
| grammar | 7 | 7/7 | fences, comments, escapes, precedence, member access, round-trip |
| streaming | 4 | 4/4 | chunked input equals the batch parse, plus late fences and truncated escapes |
| entry | 7 | 7/7 | root selection rules |
| evaluation | 9 | 9/9 | kinds, ref cycles, operators, builtins, custom functions |
| errors | 12 | 12/12 | error codes, statement ids, structural error objects |
| state | 5 | 5/5 | `$state` auto-declare, bindings, forms, and validation rules (1 case with 19 sub-checks) |
| actions | 10 | 10/10 | action plans, queries, mutations, custom actions |
| editing | 5 | 5/5 | patch merge, delete and GC |
| interactions (level 2) | 12 | 12/12 | `interactions.json` replayed on the runtime: host events, state, tool calls |
| **Total** | **71** | **71/71** | 59 program cases (level 1) + 12 interaction checks (level 2) |

**Audit note.** Every case folder in the fixture tree is loaded. Nothing is skipped or `#[ignore]`d. The fixture folder holds 144 *files*, so an earlier count of "144 fixtures" counted files, not cases: 58 `expected.json` + 54 `input.oui` + 12 `interactions.json` + 9 `README.md` + 5 `patch.oui` + 4 `chunks.json` + 1 `validation.json` + `library.json`.

### Components

Two libraries matter here, with different names:

1. The fixtures use a 12-component **test library** (`library.json`). It is parser-level, and `openui-lang` handles all of it.
2. `openui-native` draws OpenUI's **react-ui `openuiLibrary`**, which is what models are prompted with. It implements 62 components, all names in react-ui's 82-entry `openuiLibrary` (`BarChart`, `LineChart` and `AreaChart` are the names react-ui's condensed charts register). Anything else is drawn as a visible `unsupported: <Name>` box, not dropped.

This table lists components only. Their props are given by the docs signatures: `openui_native::library()` renders the prompt signatures, and [crates/openui-native/README.md](crates/openui-native/README.md) describes them.

| Component (props per docs signatures) | Drawn | Interactive | Golden test |
|---|---|---|---|
| Card, CardHeader, TextContent | ✓ | — | `card`, `text` |
| Callout | ✓ | — | `callout` |
| Steps, StepsItem | ✓ | — | `steps` |
| Buttons, Button | ✓ | press runs the action plan | `buttons` |
| Stack | ✓ | — | `stack` |
| Table, Col | ✓ | — | `table` |
| Tabs, TabItem | ✓ | switch tabs | `tabs` |
| Form, FormControl | ✓ | form state on submit | `form` |
| Input, TextArea | ✓ | keyboard editing, `$binding` write-back | `form` |
| Select, SelectItem | ✓ | open, choose | `form` |
| CheckBoxGroup/Item, RadioGroup/Item, SwitchGroup/Item | ✓ | toggle | `form` |
| Slider | ✓ | press snaps to the nearest step | `form` |
| BarChart, LineChart, PieChart, Series | ✓ | animated values | `charts` |
| Image | placeholder (frame + alt) | — | `media` |
| Separator, Tag, TagBlock, Icon | ✓ | — | `media`, `card` |
| MarkDownRenderer, CodeBlock, InlineHeader, Label, TextCallout | ✓ (Markdown: headings, lists, fenced code; inline marks dropped; code in Inter, not monospace) | — | `markdown` |
| Accordion, AccordionItem | ✓ | open one section at a time | `lists` |
| ListBlock, ListItem, IconButton | ✓ | press runs the action | `lists` |
| Text, BoldText, IconText, MetricIndicatorInline, MetricIndicatorWithStrikethrough | ✓ (previous value dimmed, not struck through) | — | `metrics` |
| AreaChart, HorizontalBarChart, SingleStackedBarChart, RadialChart | ✓ (RadialChart drawn as a donut) | animated values | `charts2` |
| Chips, ChipItem, OptionCards, OptionCard | ✓ (shows `defaultValue`; selection not yet interactive) | — | `choices` |
| ImageBlock, ImageGallery, ImageText, ImageTextLarge | placeholder with alt text (no image loading) | — | `choices` |
| anything else | `unsupported: <Name>` | — | `unsupported` |

Not drawn yet (20): Carousel, Modal, DatePicker, EditableTable, EntityList, the Radar/Scatter charts with ScatterSeries/Point and Slice, and the `*CardBlock`/`*CardItem` composites (Snippet, Overview, Context, Composite, Visual).

## Streaming

- `StreamParser::push(chunk, complete)` is incremental. Statements behind a watermark are lexed, parsed and materialized once, so each chunk re-parses only the statements still being written. A closing fence or comment that rewrites earlier text resets the watermark. Every push returns a full `ParseResult`, with `incomplete` set until the stream ends. Conformance checks that the streamed result equals the batch parse.
- `Surface::update` mounts the newer parse and replays the user's edits on top of it. Typed input, focus, the selected tabs and running springs survive each chunk. New nodes reveal on a 300 ms critically damped spring. Numbers in tables and charts count up on a 750 ms spring that never overshoots.
- `Surface::advance(dt)` returns `false` once nothing is moving, so an idle window draws nothing.

## Architecture

```text
 model tokens ──► openui-lang ────────────────────────► openui-native ──────────────────────► pixels
                  StreamParser  (lexer, statements,     build.rs   component → Node
                                 streaming re-parse)    weaver-layout   flexbox → rects (+ springs)
                  eval / Env    (refs, $state, builtins) node.rs   Node → one SVG document
                  Runtime       (actions, forms,        resvg / tiny-skia   SVG → RGBA Pixmap
                                 queries, mutations)
                  merge         (edit/patch replies)    Surface    update / advance / press / key / draw
                                                              │
                     ┌────────────────────────────────────────┴───────────────┐
                     ▼                                                        ▼
        openui-native-demo                                            weaver-overlay
        winit + softbuffer window (Wayland/X11), --gif headless        desktop agent overlay (bonus app)
```

Crates:

- [`crates/openui-lang`](crates/openui-lang): the parser, evaluator, runtime, validation and patch merge. Pure Rust, with no UI.
- [`crates/openui-native`](crates/openui-native/README.md): the native renderer, `Surface`, its component table, and the golden tests.
- [`crates/openui-native-demo`](crates/openui-native-demo): the demo window and the headless GIF renderer.
- [`crates/weaver-overlay`](crates/weaver-overlay/README.md): see below.

Layout, charts, icons and motion come from small companion crates: `weaver-layout`, `weaver-charts`, `weaver-icons` and `weave-motion`. These are public git dependencies, locked by `Cargo.lock`.

## Bonus: weaver-overlay

[`weaver-overlay`](crates/weaver-overlay/README.md) is a desktop agent overlay built on the same renderer. A hotkey captures the screen and asks a vision model about it. The answer streams back as OpenUI Lang and is drawn in a floating card, with `Highlight`/`Arrow`/`Step` anchors pointing at things on screen. It is a separate (Application-track) entry. The renderer submission is `openui-lang` + `openui-native` + the demo.

## Known gaps

- Components outside the table above are drawn as `unsupported`. `Image` is a placeholder; nothing is fetched.
- Text editing is append and backspace only. There is no caret movement, selection, IME or clipboard.
- The demo ships no `ToolProvider`, so queries and mutations resolve to their defaults.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <http://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <http://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
