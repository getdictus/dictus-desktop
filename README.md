# Proofs for PR #150: arrow keys in the sound pack picker

The real `SoundPackPicker` in the PR's test page (Tauri calls mocked), same key
presses on both sides. Before: `main` at f2e7994. After: 0aa501d.
Chromium 153 and WebKitGTK 26.0, Linux, headless.

- `before/walk-*.txt`, `after/walk-*.txt`: focus, chosen pack and saved packs after each key
- `*-0-rest.png`: at rest
- `*-1-after-ArrowRight.png`: focus on Wood, then Right arrow
- `*-2-then-Tab.png`: after five arrows, then Tab

At rest, Chromium before/after are byte-identical. The WebKit "after" capture
differs from "before" by at most 2/255 on one channel in the chosen pack,
caught during its colour transition; two reruns with the fix were
byte-identical to "before".

| | Before | After |
| --- | --- | --- |
| Right arrow from Wood | ![](before/webkit-1-after-ArrowRight.png) | ![](after/webkit-1-after-ArrowRight.png) |
| Five arrows, then Tab | ![](before/webkit-2-then-Tab.png) | ![](after/webkit-2-then-Tab.png) |
