# macOS proofs for PR #140 (#134, #135)

| | Commit | Build |
| --- | --- | --- |
| Before | `main` at `f2e7994` | `bun run tauri build --debug --bundles app` (Dictus Dev, ad-hoc signed) |
| After | PR head `d93bde31f9acddc8c031ecf446fc73a0e2ff24bd` (contains `origin/main`) | same command, same worktree |

Conditions, same for both, 2026-12-24: macOS 27.2.1 (26B131), M1 Pro, built-in display 1512x982 at 2x, overlay position Bottom. Capture with ScreenCaptureKit, overlay window only, on a plain grey background. Model: Moonshine Base. Voice: `say`, through the speakers and the built-in microphone. Recording toggled with SIGUSR2.

## #135: pill and circle closing

Times start at the first frame where the pill is below 95 % opacity. "Gone" is below 5 %. One run per case and build.

| Case | Build | Pill gone | Circle fade starts | Circle gone | Window hidden |
| --- | --- | --- | --- | --- | --- |
| Normal end, circle up when the fade starts | before | +228 ms | never, fully opaque | only with the window | +1099 ms |
| | after | +238 ms | +0 ms | +238 ms | +1121 ms |
| Cancel with `--cancel` | before | +237 ms | never, fully opaque | only with the window | +1107 ms |
| | after | +250 ms | +0 ms | +250 ms | +1102 ms |

#135 is reproduced before and no longer happens after, in both cases: pill and circle have the same opacity on every measured frame of the fade.

Files per case (`normal-end`, `cli-cancel`): `compare-*.png` (before left, after right), `before-*` and `after-*` as `.png` sheet, `.mp4`, `-frames.csv` (raw pixel values per frame), `-events.txt` (triggers, same clock). `*-timings.txt` has the computed lines; `tools/` the scripts.

Sheet rows show the latest saved still at that time. Stills are saved at most every 32 ms, so a row can lag, and its shade can differ slightly from the exact time; the table uses every frame in the CSV. After the last changed frame (about +300 ms) the capture delivers no new frame until the hide.

## Not tested

The app was started from a process without the macOS Accessibility permission. No setting was changed. So:

- **Text insertion.** The dictation was transcribed, then the paste failed (`Enigo state not initialized`) in both builds. The overlay is hidden by the same call after a successful or a failed paste.
- **The real Escape key.** `--cancel` runs the same cancel function, but says nothing about the key.
- **#134, mouse over the circle.** Not reproduced before, so not tried after: moving the pointer without posting mouse events did not trigger the hover style.
- **Clicks on the hidden overlay** (`pointer-events`, added in `d93bde3`).
