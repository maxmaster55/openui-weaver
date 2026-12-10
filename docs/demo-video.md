# Demo video: Renderer track (60–90 s)

The video needs to show three things, and it needs to show them on screen rather than just say them:

1. A native window draws OpenUI Lang **while it streams**.
2. Coverage is a number: **71/71 spec fixtures**.
3. A stranger can install it.

Numbers measured for this script (release build, Linux x86_64, rustc 1.100.0):

| What | Value | How |
|---|---|---|
| `openui-native-demo` release binary | **9.0 MB** (9,424,056 bytes, stripped) | `ls -l target/release/openui-native-demo` |
| Peak RAM, full scripted run headless (`--gif`) | **≈ 23 MB** max RSS | `getrusage(RUSAGE_CHILDREN)` around `openui-native-demo --gif out.gif` |
| Spec fixtures | **71/71** (59 program + 12 interaction) | `cargo test -p openui-lang --test conformance -- --nocapture` |

The window's RSS was not measured on a real display. That adds the compositor buffer, which is about 4 bytes per window pixel. Measure it with `grep VmHWM /proc/$(pgrep openui-native-demo)/status` while recording, and update the overlay text if it differs.

## Shot list

| # | Time | Shot | On screen / voice-over |
|---|---|---|---|
| 1 | 0–6 s | Title card over a frame of the settled demo window. | "OpenUI Lang, rendered natively in Rust. No browser, no webview." |
| 2 | 6–22 s | **Side by side, same tokens.** Left: the React renderer, from the upstream `openui` repo playground with `@openuidev/react-ui`. Right: `openui-native-demo`. Paste `crates/openui-native-demo/assets/reply.oui` into the React side, chunked at the same pace (28 chars / 70 ms). If the React side cannot be fed chunked, play the native side alone and show the same `.oui` file in an editor pane. | "Same reply, same chunks: the native card fills in as the tokens arrive." |
| 3 | 22–34 s | Native window only. Click a Select, type into the Input and press Send. Show the terminal printing the `continue_conversation` event. | "It's real UI: forms, bindings and action plans run in the Rust runtime." |
| 4 | 34–46 s | Terminal: `cargo test -p openui-lang --test conformance -- --nocapture`. Scroll to the area table, then hold on `conformance: 71/71 pass`. | "Every OpenUI Lang 1.0 spec fixture passes: grammar, streaming, state, actions, editing, and 12 interaction replays." |
| 5 | 46–58 s | Same window on **Wayland** (sway or GNOME), then on **X11** (an Xorg session, or `WAYLAND_DISPLAY= cargo run ...` under XWayland). Put a corner label on each. | "winit + softbuffer: one binary, Wayland and X11." |
| 6 | 58–68 s | Terminal: `ls -lh target/release/openui-native-demo` (9.0M), then `grep VmHWM /proc/$(pgrep openui-native-demo)/status`. | "9 MB binary, about 23 MB of RAM." |
| 7 | 68–80 s | Terminal from an empty directory: `git clone https://github.com/maxmaster55/openui-weaver && cd openui-weaver && cargo run --release -p openui-native-demo`. Cut the compile time, then the window appears. | "Three commands to run it yourself." |
| 8 | 80–88 s | End card with the repo URL, "71/71 spec fixtures", and the crate names `openui-lang` and `openui-native`. | — |

## Recording

`docs/record-demo.sh [out.mp4] [seconds]` builds the demo and starts it. You click the window to pick the region, and the script restarts the demo so the recording begins on the first streamed chunk. It uses:

- **Wayland (wlroots):** `wf-recorder` + `slurp`. On GNOME or KDE, use the desktop's recorder or OBS instead.
- **X11:** `ffmpeg -f x11grab` on the window rectangle from `xwininfo`.

The script only runs when you start it. Nothing in the build or tests calls it.

For a silent loop without any display (README hero, fallback for shot 2):

```sh
cargo run --release -p openui-native-demo -- --gif docs/demo.gif
```

## Checklist before upload

- [ ] Inter is installed on the recording machine. Without it the demo stops with a font error and does not fall back.
- [ ] Shot 2's React side really uses the same `.oui` text. Do not claim token-identical streaming if it was pasted whole.
- [ ] Re-measure the binary size if the code changed: `cargo build --release -p openui-native-demo && ls -l target/release/openui-native-demo`.
- [ ] The video is 60–90 s, and the README hero image is replaced with the video link.
