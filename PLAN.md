# Burn The Chat (OpenUI buildathon, Dec 8–20 2026; voting closes Dec 21)

Rules that matter: as many builds as you like, each its own post (tag @openuidev on X/LinkedIn).
One track prize per build; "Hottest Build" (most upvotes) stacks on top.

## Entry 1 — Renderer track (Mac Studio M5 Max). Main bet.
**openui-weaver**: OpenUI Lang rendered natively in Rust via weaver_ui (no Rust renderer exists today:
React/RN/Vue/Svelte/Angular/SwiftUI/Compose/channels only).
Judged: spec coverage · streaming quality · the code. Must have install steps + working example.
- `openui-lang` crate: streaming parser + evaluator for OpenUI Lang 1.0 (spec/language.md),
  editing/patch semantics. Proof of coverage = pass all 71 fixture cases (144 files) in openui/spec/fixtures/1.0, CI badge.
- Mapper: openuiLibrary components (Stack, Card, TextContent, Form, Input, Select, Button(s), Tabs,
  Table, BarChart, ...) -> weaver_ui Nodes; @ToAssistant actions -> weaver commands.
- Render: weaver_ui animated Scene (pen-traced borders, spring glides, chart morphs) to
  native window, WASM/browser, and Linux /dev/fb0.
- Streaming demo: tokens in -> UI grows live, side-by-side with the React renderer.

## Entry 2 — Wildcard (Vision Pro M5). Same core, different build.
OpenUI on a ~$15 itel IT9220 feature phone (64 MB RAM, 240x320, keypad) running Max's own
Linux 6.12 port + WeaverOS. A model answers with UI on a keypad phone. Needs real-device video.

## Entry 3 (optional) — animation layer for the official React renderer
`@weave/openui-motion` using weave-motion/js springs: stream-in reveal, FLIP layout, number glide,
chart morph, reduced-motion aware. Upstream PR to thesysdev/openui = visibility + upvotes.

## Winning moves
- Spec-fixture pass rate on the README (judges score "spec coverage" 1–5: make it a number).
- Side-by-side streaming video: React vs weaver, same prompt, same tokens.
- Tiny footprint numbers (binary size, RAM on the 64 MB phone).
- `cargo install` / `npx` one-liner; Nebius free model in the example.
- Post early for upvotes; leaderboard is public. Ship before Dec 18, polish after.
