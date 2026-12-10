#!/usr/bin/env bash
# Records the openui-native-demo window for the Renderer-track video (docs/demo-video.md).
# Run it by hand on a desktop session; nothing calls it automatically.
#   docs/record-demo.sh [out.mp4] [seconds]
# Wayland: wf-recorder, wlroots compositors only, e.g. sway or Hyprland. GNOME/KDE
#   need the desktop's own recorder or OBS; select the window with slurp.
# X11: ffmpeg x11grab of the demo window's rectangle (from xwininfo).
set -euo pipefail

out="${1:-demo-$(date +%Y%m%d-%H%M%S).mp4}"
secs="${2:-20}"
repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="${CARGO_TARGET_DIR:-$repo/target}/release/openui-native-demo"

need() { command -v "$1" >/dev/null || { echo "missing: $1" >&2; exit 1; }; }

cargo build --release -p openui-native-demo --manifest-path "$repo/Cargo.toml"

if [[ -n "${WAYLAND_DISPLAY:-}" ]]; then
    need wf-recorder; need slurp
    "$bin" &
    demo=$!
    trap 'kill "$demo" 2>/dev/null || true' EXIT
    echo "click the demo window (slurp) to start recording ${secs}s"
    geom="$(slurp)"
    # Restart the demo so the recording starts with the stream, not a settled card.
    kill "$demo"; wait "$demo" 2>/dev/null || true
    "$bin" & demo=$!
    timeout --signal=INT "$secs" wf-recorder -g "$geom" -f "$out" || true
else
    need ffmpeg; need xwininfo
    "$bin" &
    demo=$!
    trap 'kill "$demo" 2>/dev/null || true' EXIT
    echo "click the demo window (xwininfo) to start recording ${secs}s"
    info="$(xwininfo)"
    x=$(awk '/Absolute upper-left X/ {print $4}' <<<"$info")
    y=$(awk '/Absolute upper-left Y/ {print $4}' <<<"$info")
    w=$(awk '/Width:/ {print $2}' <<<"$info")
    h=$(awk '/Height:/ {print $2}' <<<"$info")
    kill "$demo"; wait "$demo" 2>/dev/null || true
    "$bin" & demo=$!
    sleep 0.3 # let the window map at the same place before grabbing
    ffmpeg -loglevel error -y -f x11grab -framerate 60 -video_size "$((w / 2 * 2))x$((h / 2 * 2))" \
        -i "${DISPLAY:-:0}+$x,$y" -t "$secs" -c:v libx264 -pix_fmt yuv420p -crf 18 "$out"
fi
echo "wrote $out"
