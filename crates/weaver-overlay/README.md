# weaver-overlay

Ask about your screen, get an answer drawn on top of it. A hotkey captures the
screen and sends it to a vision model. The model answers in
[OpenUI Lang](https://github.com/thesysdev/openui) (the spec is
`spec/language.md` in that repo), and the overlay draws the reply
as it streams in:

- the OpenUI components go in a floating card, in OpenUI's dark look (Inter,
  accent `#155dfc`);
- `Highlight`, `Arrow` and `Step` anchors are drawn on the screen itself,
  pointing at what the answer talks about.

The demo GIF is build output and is not committed. Render it over any
screenshot (use a test screen, not your real desktop):

```sh
cargo run --release -p weaver-overlay -- render --screenshot shot.png \
  --reply crates/weaver-overlay/examples/wifi-mint.oui --out target/overlay-frames
ffmpeg -framerate 30 -i target/overlay-frames/frame-%04d.png \
  -vf "split[a][b];[a]palettegen[p];[b][p]paletteuse" crates/weaver-overlay/assets/demo.gif
```

## Run

```sh
export NEBIUS_API_KEY=...          # or WEAVER_OVERLAY_KEY_VAR=NAME_OF_YOUR_VAR
cargo run --release -p weaver-overlay -- daemon
weaver-overlay ask "how do I connect to wifi?"   # or press the hotkey / your bind
```

- The model defaults to `Qwen/Qwen2.5-VL-72B-Instruct` on Nebius. Point it
  elsewhere with `WEAVER_OVERLAY_BASE_URL` and `WEAVER_OVERLAY_MODEL`; any
  OpenAI-compatible endpoint with vision works.
- `--canned-reply examples/wifi-mint.oui` replays a reply file instead of
  calling the model, so no key is needed.
- `weaver-overlay prompt` prints the system prompt.
- `weaver-overlay render --screenshot shot.png --reply r.oui --out frames/`
  plays a reply over a screenshot without a display.

Inter has to be installed (`Inter-{Regular,Medium,SemiBold}.ttf`, for example
in `~/.local/share/fonts`). The overlay won't start without it rather than draw
OpenUI in another font.

## Smart ball

While the agent works on its own (waiting for the model, running a command,
clicking or typing), the card collapses into a 56 px
[weaver-orbs](https://github.com/maxmaster55/weaver-orbs) orb on a dark round
backdrop, in the least busy screen corner. It waits 600 ms first, so a quick
answer never flashes a ball. When the agent needs you (a permission, the
answer, an error, an interactive card) it flies back and opens into the card.
All of this is one critically damped spring (~0.3 s, no bounce).

![The smart ball in the bottom-right corner](assets/ball.png)

- **The orb shows what is happening:** *Breathing* while waiting for an answer, or
  *Solving* inside a task. *Composing* while the reply streams. *Listening* during a
  capture. *Weaving* for clicks, keys and pastes. *Working* for commands and file
  writes. *Searching* for URLs and `curl`/`wget`.
- **Picking the corner:** if the conversation already took a screenshot, the
  ball uses the corner (240×240) with the fewest edges in that screenshot.
  Otherwise, on X11, it uses the corner with the fewest windows
  (`_NET_CLIENT_LIST`) covering it or crossing it. It avoids the pointer's
  corner and the active window's title-bar buttons. When nothing is known,
  it picks bottom-right. The ball never captures the screen just for this.
- **Your keyboard stays yours:** while the ball is up, the overlay grabs no
  keys, not even Esc, and only the ball itself takes clicks. **Click the ball**
  to bring back the card with the current progress. Esc then stops the task,
  as before.
- `--no-ball`, or `WEAVER_OVERLAY_BALL=0`, keeps the full card on screen.
  `--ball` overrides the environment variable. `--ball-size 56` sets the orb's
  size, and `--ball-corner auto|tl|tr|bl|br` sets its corner.
- `weaver-overlay render --card ball --screenshot shot.png --reply cmd.txt --out frames/`
  renders the collapse → fly → return sequence without a display.

## Asking for values

The model can call `ask_value {label, kind: text|number|secret|choice, choices?, hint?}`.
The ball comes back as an input card that takes the keyboard; Enter sends, Esc skips.
A `choice` shows one button per choice. A `number` must parse before Enter sends it.

Secrets (`kind: "secret"`) never reach the model:

- The field shows one `•` per character. The typed value lives only in `secret::Secret`,
  a byte buffer reserved up front (no reallocation copies) and zeroed on drop. Its `Debug` prints `••••`.
- The model gets a handle, `{{secret:1}}`, and puts it where the value goes.
  The executor substitutes the value at run time:
  - in `run_command`, the handle becomes `"$WEAVER_SECRET_1"`, a shell variable the script reads from its
    stdin (`IFS= read -r WEAVER_SECRET_1`). It is never on argv and never exported, so it is not in
    `/proc/<pid>/environ` of the shell or its children. A value with a line break is refused;
    - Remaining risk: a command that puts `"$WEAVER_SECRET_1"` on another program's argv (e.g. `curl -u`)
      exposes it in that program's `/proc/<pid>/cmdline` while it runs. The permission card shows such commands.
  - in `write_file`, it becomes the file content.
  - Command output is masked (`••••`) before the model reads it.
- When `run_command` starts with `sudo` and has `password: "{{secret:n}}"`, the command runs as
  `sudo -S -p '' …` and the password goes on stdin. The permission card says "uses your password".
  Such a command always asks for permission, even when commands are "always allowed".
- Permission cards show handles as `••••`. Secrets are dropped (zeroed) as soon as the task ends.
- Preview with `render --card secret|ask|choice|sudo`.

## Canvas and shared state

A widget's components share its `$vars` and update live:

- `Slider(…, $r)` binds two ways. Dragging writes `$r`; a plain-number `$var` stays a number.
- `Toggle(name, label, $on)` is a pill switch bound to a boolean.
- `Canvas(shapes, width, height)` draws `Rect`, `Circle`, `Line`, `Path`, `TextAt` and `Arc`.
  - It is scaled to the card's width.
  - Any prop may be an expression over `$vars` and `$t`, the seconds since the widget appeared.
  - Colours are CSS colours or tokens (`accent`, `text`, `muted`, `surface`, `elevated`, `chart1`…`chart6`).
  - Path data and colours are checked, so a value cannot break out of the SVG.

Only a reply that reads `$t` ticks every frame (`Surface::animated`). Otherwise frames come only from input or state changes.
Example: `crates/openui-native/tests/cases/canvas.oui` (golden `tests/golden/canvas.png`).

## Pinned widgets

A finished reply card shows a **Pin** pill under it. Pressing it turns the reply into a pin: the
widget, with what the user already set, stays where the card was, and the card goes. A reply can ask
for this itself with a `$pin = true` statement (it is pinned as soon as it shows).

- Each pin has a header pill: drag it by the grip (the same 4 px threshold as the card, kept on
  screen), close it with the ×. A pin stays until it is closed, across tasks and restarts.
- Pins are saved as `$XDG_CONFIG_HOME/weaver-overlay/pins/pin-<id>.json` (source, position, width
  and the `$var`s the user changed); the daemon restores them on start. The × deletes the file. A
  file that no longer parses is reported and left alone.
- While idle the overlay stays mapped for the pins only: its input region is the pins, so the rest
  of the screen is click-through, and it takes no keyboard. Clicking a pin gives it the keyboard;
  Esc or a click elsewhere hands it back.
- A pin redraws only on input or while it animates (`$t`); a static pin costs no frames.
- When the agent captures or acts, the whole overlay hides, pins included, so pins never show up in
  screenshots and are never clicked by the agent. Buttons inside a pin do nothing (its task is over).
- `weaver-overlay render --card pins` draws a reply with its Pin pill beside two pins.

## Where it runs

| Desktop | Status | Notes |
|---|---|---|
| X11 (any WM) | ✅ verified live (Cinnamon) | built-in hotkey `Super+a` (`--hotkey`); also grabs the Copilot key (`Shift+Super+F23`) when present |
| sway | ✅ verified live (nested) | wlr-layer-shell + wlr-screencopy |
| Hyprland | expected to work, untested | wlr-layer-shell + wlr-screencopy |
| niri | expected to work, untested | wlr-layer-shell + wlr-screencopy |
| KDE Plasma (Wayland) | expected to work with `--capture-cmd`, untested | has layer-shell but no wlr-screencopy |
| GNOME (Wayland) | ❌ **unsupported** | Mutter has no wlr-layer-shell; the daemon exits with an error saying so. Use an X11 session. |

Wayland has no global hotkeys, so bind `weaver-overlay ask` in your compositor.

**sway** (`~/.config/sway/config`)
```
bindsym $mod+a exec weaver-overlay ask
```

**Hyprland** (`~/.config/hypr/hyprland.conf`)
```
bind = SUPER, A, exec, weaver-overlay ask
```

**niri** (`~/.config/niri/config.kdl`, inside `binds { }`)
```
Mod+A { spawn "weaver-overlay" "ask"; }
```

**KDE Plasma**: System Settings → Shortcuts → Add Command → `weaver-overlay ask`.
Start the daemon with Spectacle doing the capture:
```sh
weaver-overlay daemon --capture-cmd 'spectacle -b -n -f -o {out}'
```

## What the card can draw

The card is an [openui-native](../openui-native/README.md) `Surface`: OpenUI's
components in OpenUI's dark tokens. Replies are parsed and evaluated by
openui-lang, so `$state`, expressions and forms work as in OpenUI.

PC control uses OpenUI `Mutation` tools. A button's `@Run(ref)` (or a task
step named `next`) asks permission first: Allow once, Allow for this task, Always allow (that kind of action, saved in
`~/.config/weaver-overlay/always-allow`; `weaver-overlay permissions --reset` forgets them), or
Deny. Enter allows once; Escape denies. The overlay hides before it types or
clicks so input goes to the focused window, never itself. Tools:

- `paste_text {text, terminal?}` — clipboard + Ctrl+V (Ctrl+Shift+V in a terminal)
- `press_keys {keys}` — a chord like `ctrl+s`
- `click {x, y, button?, double?}` — screenshot pixels
- `scroll {x, y, dy}`
- `open_url {url}` — http(s) via `xdg-open`

There is no shell tool. On Wayland, actions need `wtype`/`ydotool`/`wl-copy`
on PATH; otherwise the card shows an error.

| Component | Drawn |
|---|---|
| everything openui-native draws (cards, text, callouts, steps, buttons, forms, tables, charts, tabs, …; see its coverage table) | ✅ in the card |
| Highlight, Arrow, Step | ✅ on the screen, not in the card |
| anything else | an `unsupported: <Name>` note in the card |

- Buttons run their action plan in the runtime. `@ToAssistant("…")` (or no
  action: the label is sent, as in OpenUI) becomes the next user turn, with a
  fresh screenshot. `@Run` of a PC `Mutation` shows the permission card, then
  runs the action if you allow it. A plan that ends in any other event
  (`@OpenUrl`, …) shows an error; `@Set` and other state changes just update
  the card.

## How a reply streams

Model tokens arrive on their own thread and are queued, not parsed. Once per
frame `UiSource` feeds what arrived to one `openui_lang` `StreamParser`, which
re-parses only the statements still being written, and the card is updated
with the result (user input and running springs survive). When the model
finishes, `UiSource::finish` parses strictly: a cut-off reply or a parse issue
other than an unknown component is an error card.

The card's raster is cached by openui-native and re-rendered only when it
changed; each frame only the screen area that changed is cleared and redrawn,
and only that damage is sent to X11 or Wayland.

## Develop

```sh
cargo test -p weaver-overlay
cargo clippy --workspace --all-targets -- -D warnings
crates/weaver-overlay/scripts/live-x11.sh      # on a real X11 session
crates/weaver-overlay/scripts/live-sway.sh     # nested sway on X11
```
