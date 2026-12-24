# macOS proofs for PR #140 (#134, #135)

**Status: "before" only.** No fixed head that contains `origin/main` was on the PR branch by 12:42 Paris time on 2026-12-24 (it was still `46826128`), so there is no "after" here yet.

- Before: `main` at `f2e7994`, `bun run tauri build --debug --bundles app` (Dictus Dev, ad-hoc signed).
- After: not built.
- macOS 27.2.1 (26B131), M1 Pro, built-in display 1512x982 at 2x, overlay position Bottom.
- Capture: ScreenCaptureKit, overlay window only, on a plain grey background. Model: Moonshine Base. Voice: `say`, through the speakers and the built-in microphone. Recording toggled with SIGUSR2.

## Before

Times start at the first frame where the pill is below 95 % opacity. "Gone" is below 5 %.

| Case | Pill gone | Circle | Window hidden |
| --- | --- | --- | --- |
| Normal end, circle up when the fade starts (`before-normal-end`) | +228 ms | never fades, fully opaque | +1099 ms |
| Cancel with `--cancel` (`before-cli-cancel`) | +237 ms | never fades, fully opaque | +1107 ms |

#135 is reproduced in both. Each case: `.png` frame sheet, `.mp4`, `-frames.csv` (raw pixel values per frame), `-events.txt` (triggers, same clock). Between the last changed frame (about +300 ms) and the hide, the capture delivers no new frame: later rows of the sheets repeat that last frame. One run per case.

## Limits and what is not proven

The app was started from a process without the macOS Accessibility permission. No setting was changed. So:

- **No text was inserted.** The dictation was transcribed, then the paste failed (`Enigo state not initialized`). The overlay is hidden by the same call after a successful or a failed paste.
- **The real Escape key was not tested.** `--cancel` runs the same cancel function, but says nothing about the key.
- **#134 (hover) was not reproduced or tested.** Moving the pointer onto the circle without posting mouse events did not trigger the hover style.
