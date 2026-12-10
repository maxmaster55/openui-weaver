# openui-native

openui-native draws OpenUI replies natively, in OpenUI's own look (react-ui dark tokens, Inter, accent `#155dfc`). It does not use a browser or webview.

Pipeline:

1. **Parse.** `openui-lang` parses the reply. Its runtime evaluates `$state`, form state and action plans.
2. **Build nodes.** `build.rs` turns each component into a drawable `Node`.
3. **Lay out.** `weaver-layout` does the flexbox layout. It returns absolute rects.
4. **Paint.** `node.rs` writes one SVG document. Charts come from `weaver-charts`, icons from `weaver-icons`.
5. **Rasterise.** `resvg`/`tiny-skia` turn the SVG into a premultiplied RGBA `Pixmap`.

Motion uses `weave-motion` springs:
- **Reveals and UI movement:** a 300 ms critically damped spring (no bounce), shared with weaver-overlay through `openui_native::motion`.
- **Count-ups and chart values:** a critically damped spring that arrives in about 750 ms and never overshoots. A test checks this.

```rust
let mut parser = openui_lang::parser::StreamParser::new(openui_native::library());
let mut s = openui_native::Surface::new(openui_native::library(), parser.push(chunk, false), 480.0, Box::new(openui_native::NoTools), true)?;
s.update(parser.push(next, true));         // streaming: user input and running springs survive
while s.advance(1.0 / 60.0) { s.draw(&mut window.as_mut(), at, 1.0)?; }
for e in s.press(x, y) { /* e.kind == "continue_conversation" → send e.message */ }
s.key(openui_native::Key::Char('a'));      // typed into the focused Input/TextArea
```

Drawing has two layers:
- `Surface::raster()` returns the surface's own `&Pixmap` (width × `height()`). It re-renders only after something changed (an update, input, a spring step, a resize); otherwise it is the cached pixmap from the last call. Use it to composite the panel yourself, as weaver-overlay does.
- `Surface::draw(target, transform, opacity)` blits that raster into a caller-owned `PixmapMut` (a window buffer, a screenshot). The caller keeps the target, so nothing screen-sized is allocated per frame.

`advance` returns whether anything is still moving; when it returns `false` the host can stop drawing until the next update or input.

`Surface::hosting(&[..])` leaves named components out so the host can draw them itself. weaver-overlay uses it for its screen anchors.

## Component coverage

| Component | Drawn | Interactive | Golden |
|---|---|---|---|
| Card, CardHeader, TextContent | ✓ | — | `card`, `text` |
| Callout (info/success/warning/error/neutral) | ✓ | — | `callout` |
| Steps / StepsItem | ✓ | — | `steps` |
| Buttons / Button (primary/secondary/tertiary) | ✓ | You can press it. The action plan runs through the runtime; `@ToAssistant` emits `continue_conversation`, and a button with no action sends its label. | `buttons` |
| Stack (row/column, gap, align, justify, wrap) | ✓ | — | `stack` |
| Table / Col (number columns right-aligned and counted up) | ✓ | — | `table` |
| Tabs / TabItem | ✓ | You can switch tabs. | `tabs` |
| Form / FormControl | ✓ | Buttons carry `form_name` and form state. | `form` |
| Input, TextArea | ✓ | Editable from the keyboard. Edits write the bound `$state` or the form field. | `form` |
| Select / SelectItem | ✓ | Opens and closes, and you can choose an item. | `form` |
| CheckBoxGroup, RadioGroup, SwitchGroup (+ items) | ✓ | You can toggle them. | `form` |
| Slider | ✓ | A press snaps to the nearest step. | `form` |
| BarChart, LineChart, PieChart / Series (weaver-charts) | ✓ | Values grow and morph on the progress spring. | `charts` |
| Image | Placeholder only: frame, icon and alt text | — | `media` |
| Separator, Tag, TagBlock, Icon (weaver-icons) | ✓ | — | `media`, `card` |
| Anything else | A visible `unsupported: <Name>` note | — | `unsupported` |

Tests:
- `tests/golden.rs` compares every case against `tests/golden/*.png`. Run with `UPDATE_GOLDEN=1` to regenerate the goldens.
- `tests/interaction.rs` covers press, keys, Select, toggles, sliders, tabs, and streaming springs. It also checks that every component in the table appears in some golden case.

## Demo

`crates/openui-native-demo` is a winit + softbuffer window that streams `assets/reply.oui` chunk by chunk. winit uses Wayland when `WAYLAND_DISPLAY` is set and X11 otherwise. You can click, type and press Send.

To render the same run headless:

```
cargo run --release -p openui-native-demo -- --gif crates/openui-native-demo/assets/demo.gif
```

The GIF shows the reply streaming and settling, then a follow-up being typed and sent. It is build output: `assets/*.gif` is git-ignored, so render it locally rather than committing it.

## Honest gaps

- **Missing components.** react-ui's wider genui catalogue is not implemented. That includes:
  - Accordion, Carousel, Modal, DatePicker, CodeBlock and Markdown.
  - Area, radar, radial, scatter and condensed charts.
  - ListBlock, FollowUpBlock, IconButton and the composite card blocks.

  These render as `unsupported: <Name>`.
- **Images** are placeholders. Nothing is fetched or decoded.
- **Text editing** is append/backspace only. There is no caret movement, selection, IME or clipboard. Focus is pointer-only, with no Tab order.
- **No hover or pressed visual states.** There are no tooltips. Scrolling is the host's job.
- **No tool provider.** `Query`/`Mutation` statements run against `NoTools` unless the host supplies a `ToolProvider`.
- **No `open_url` handling.** The surface returns `open_url` and custom actions as events; it is up to the host to act on them.
- **Interactive demo untested on screen.** The demo window has not been run on a real X11 or Wayland session in this task. Only the headless path is verified.
