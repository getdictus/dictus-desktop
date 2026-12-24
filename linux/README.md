# Linux proofs for PR #140 (#134, #135)

| | Commit | .deb (debug, "Dictus Dev") | sha256 |
| --- | --- | --- | --- |
| Before | `main` at `f2e7994a3a7a65c2bcf414e97fb6939006c38b8a` | `before-main-f2e7994.deb` | `ed3cb7e58461ea48ba478c3c0183f5b84e7334aaedf714b1c310e69223af68bb` |
| After | PR head `d93bde31f9acddc8c031ecf446fc73a0e2ff24bd` (contains `f2e7994`) | `after-pr-d93bde3.deb` | `918e8a8891cd7f1536cdd2fce754229ea43f50841022f7b2564a51a7e514cd0e` |

Both built in the same worktree, 2026-12-24. The run directories of the verify skill carry `d93bde3` in their name for both, because the worktree was already on the PR head when the app ran; the `.deb` decides the build.

Conditions, same for both: private Xvfb 1280x900, empty profile, Overlay Position Bottom, Parakeet V3, private PipeWire virtual microphone, one short English clip of the private test-voices corpus (75 characters transcribed; no capture shows them). Recording toggled with `dictus --toggle-transcription`. Video at 30 fps, so timings are to about 33 ms. Two displays:

- **Nested GNOME Shell (Wayland)**: transparency is visible. GNOME puts the overlay at the top left, because a Wayland client cannot place its own window.
- **X11 without a compositor**: the transparent parts, the pill and the circle's disc come out black. Only the bars and the ✕ icon can be seen.

## #135: pill and circle closing

"Gone" is below 5 % opacity. The circle is still up from transcribing when the fade starts. One run per row and build.

| Exit | Before: circle gone after the pill | After | Files |
| --- | --- | --- | --- |
| Text inserted, X11, 75 of 75 characters received by an xterm | +833 ms | 0 ms | `sheet-x11-text-inserted.png`, `*-x11-text.mp4` |
| Text inserted, GNOME (the app logs `Text pasted successfully`; no target counted the characters) | +867 ms | 0 ms | `sheet-text-inserted.png`, `*-wayland-text.mp4` |
| Same, mouse on the circle | +867 ms | 0 ms | `sheet-hover-transcribing.png`, `*-hover-transcribing.mp4` |
| ✕ clicked while recording | +833 ms | 0 ms | `sheet-x.png`, `*-x.mp4` |

Before, the pill fades in 200 to 270 ms and the circle stays fully opaque until the window hides. After, both start and end their fade on the same frame. In the second-click run the circle crosses 5 % one frame earlier.

**How to reproduce on `main`:** dictate, stop, let the text be inserted. #102 keeps the circle up while transcribing, so it is still there when the pill fades, and it outlives the pill every time.

## #134: the circle while transcribing, mouse over it

| Build | Diameter | Dark run on the window's top row |
| --- | --- | --- |
| before | 90 px in all 26 transcribing frames | 38 px: the top is cut flat |
| after | 84 px (85 with the threshold used, as without the mouse), all 23 frames | 14 px, as without the mouse |

On Linux only the top is cut. The GTK window is 400x200, not 84 px high, so the bottom of the 90 px circle shows. On macOS the window is 84 px high and both sides are cut (Pierre's capture in #134).

On `main` the hover style can also stick. When the window hides under the mouse, the next recording opens with the circle still at 90 px although the mouse is elsewhere (first frames of `before-second-click.mp4`). With the fix the size no longer changes; a slightly darker disc can still stick in the same way (first frames of `after-wayland-text.mp4`).

## Second click on the hidden circle

Click on ✕, then again in the same place about 0.5 s later, after the fade and before the window hides (`sheet-second-click.png`). Count of `Initiating operation cancellation` in the app log:

| Build | One click | Two clicks |
| --- | --- | --- |
| before | 1 | 2 |
| after | 1 | 1 |

A click on the visible circle still cancels.

## End of post-processing, in a browser

This section is about `d93bde3`. The end of a Smart Mode dictation in the real app is in the next one. The real component of `d93bde3` was run in Chromium with the Tauri IPC mocked (`tools/browser`), 3 runs per state: pill and circle have the same opacity on every frame. They fade from about 725 to 958 ms after `hide-overlay` for processing, and from about 45 to 277 ms for transcribing.

## A dictation started during the outro (second review of `d477fbc6`)

The end of a Smart Mode dictation plays a 700 ms outro, then a timeout hides the overlay. `d477fbc6` did not keep the ID of that timeout, so it also hid the overlay of a dictation started meanwhile. Fixed in `0935968`. Everything is in `outro/`.

| | Commit | sha256 of the debug .deb |
| --- | --- | --- |
| Red | `d477fbc6ea821ee79d56f161dec4908443dc121a` | `b3f68f84d20b77271153767788188f8612a5cd50570405adcae4863e249743ac` |
| Green | `0935968` (`d477fbc6` plus the fix and its test) | `b20b4f32cf18e372ae467cbf70f08db0a1fef9461e3c920b515abce7bf99f6b9` |

**In the real app.** Same worktree, nested GNOME, empty profile, Parakeet V3, active Smart Mode "Clean Up". Its provider is the default "Custom (local)" on `http://localhost:11434/v1`, where `tools/stub.py` answers after 1.5 s with a fixed text: no key, no model, no outside service. The new dictation is a `SIGUSR2` sent 100 ms after the paste, which is when the app hides the overlay. The app logs its new overlay 307 to 319 ms after the press, so at about +410 ms, inside the 700 ms. Then one real click on the ✕, about 1.75 s after the paste. Times are ms after the paste.

| Run | Pill and circle | Cancellations logged for the click |
| --- | --- | --- |
| Red, 3 of 3 | gone at +975, +990, +961, while the new recording runs | 0, 0, 0 |
| Green, 4 of 4 | up until the click, then leave together | 1, 1, 1, 1 |
| Normal end, red | together, gone at +969 | |
| Normal end, green, 2 runs | together, gone at +1005 (circle +972, one frame earlier) and +970 | |

`sheet-again.png` and `sheet-end.png`: red on the left, green on the right. One more green attempt stopped before its paste, right after its first recording had started, while other builds had the machine swapping. It shows nothing either way and is not counted.

**In Chromium, IPC mocked.** The new `tests/overlay-outro.spec.ts` of the PR, 3 repeats: `chromium-red-d477fbc6.txt` (the new dictation fails 3 of 3: pill 0, circle 0, 0 cancellations) and `chromium-green-fix.txt` (9 of 9). The second test sends a hide while `show-overlay` still waits for the settings. It passes on `d477fbc6`, and fails if the fix clears the timeout without also resetting the outro start time.

**Earlier cases, run again on `0935968`** (`outro/fix-*.mp4`, one run each):

| Case | Pill and circle |
| --- | --- |
| Text inserted, X11, 75 of 75 characters in the xterm | together |
| Text inserted, GNOME | within one frame |
| ✕ while recording, GNOME | within one frame, 1 cancellation |
| Mouse on the circle while transcribing | within one frame, 85 px as measured before |
| Second click 0.5 s after the first | together, 1 cancellation |

A first video of the ✕ case stopped before the click (17 frames, machine loaded), so the GNOME series was run a second time; these are the videos of that second series.

The other files of this folder were made on `d93bde31`. They still stand as before/after proofs of the shared fade and the round circle, which this fix does not touch.

## The Escape key cannot be tested on Linux

The cancel shortcut is disabled on Linux in the code, in both shortcut implementations (`src-tauri/src/shortcut/tauri_impl.rs:172`, `handy_keys.rs:475`: "due to instability"). The real key was pressed on X11 while recording, in both builds: the xterm received it (75, then 76 characters) and the app logged no cancellation. The README of `proofs/134-135` blamed nested Wayland; that was wrong. Escape needs macOS or Windows, where it is registered only while recording.

## Not tested

- The real Escape key (above).
- A new dictation started from the keyboard shortcut (a signal starts it here), or with the start sound playing (this machine has no audio output, so the app gave up on it after about 300 ms).
- The hover and ✕ in the post-processing state in the real app; ✕ clicked while transcribing in the real app (in Chromium only).
- Windows.

`timings.txt` has the computed lines, `tools/` the scripts: `suite.sh` (one app run), `gap.py` (closing), `circle.py` (diameter), `sheet.py` (frame sheets). For `outro/`: `stub.py`, `smart-setup.sh` (launch and settings), `smart-run.sh` with `again.py` (one dictation), `smart_gap.py` (times and sheets, output in `outro/timings.txt`).
