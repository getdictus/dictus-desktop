# Proofs for PR #140: cancel circle clipped (#134), pill and circle closing one after the other (#135)

Tier 1, Linux, taken with the verify-dictus-desktop skill on 2026-12-18. Two debug `.deb` built on this machine:

- before: `origin/main` at `8fa9515`, sha256 `1fb7805f61b44d8d00744086ade93960dffe213ffb11c4c37716bfa248721c0d`
- after: branch `fix/134-135-overlay-circle-and-hide` at `4682612`, sha256 `752267acd954348f8432d1e30983c759c73ce32507b9fceb2386cd582c802805`

Each run: private Xvfb 1280x900, GNOME Shell 46 nested as a Wayland compositor (`launch.sh --wm gnome-wayland`). The compositor is needed because the overlay is a transparent window: without one, its transparent areas come out black and the outline of the circle cannot be seen. GNOME places the overlay at the top left (0,32), not at the bottom as the setting asks, because a Wayland client cannot place its own window. Parakeet V3 was seeded as the only model, with the private PipeWire virtual microphone. Overlay Position was set to Bottom in Settings > Advanced (None by default on Linux). Recording started with `dictus --toggle-transcription`.

Videos are 30 fps `ffmpeg x11grab` of the 420x104 region around the overlay. The `compare-*.mp4` files stack before (top) and after (bottom).

## #134: the circle

`circle-compare.png` (3x zoom), from `before-circle-*.png` and `after-circle-*.png`. Measured with `measure.py` on captures without the cursor:

| Build | At rest | Mouse over the circle |
| --- | --- | --- |
| before | 84x84, round | 90 px wide, top and bottom cut flat by the 84 px window (top row of the circle 36 px wide) |
| after | 84x84, round | 84x84, round (top row 10 px, as at rest) |

Cause: `.cancel-pill:hover { transform: scale(1.08) }` grows the 84 px circle to 90.7 px inside an 84 px overlay window (`OVERLAY_HEIGHT`). Pierre's Mac capture shows the same 90 px circle (180 physical px at 2x) next to an 84 px pill (168 px), so the mouse was over it. The fix keeps the circle at 84 px and enlarges only the icon on hover.

## #135: closing

`frames-x.png` and `frames-cancel.png` show one frame every 67 ms, before and after side by side. `fade-timings.txt` has the numbers:

| Exit | Before | After |
| --- | --- | --- |
| X button (click on the circle) | pill fades in ~300 ms, circle stays fully opaque, then vanishes at once 833 ms after the pill is gone | both fade together, same first and last frame |
| `--cancel` (the code path the Escape shortcut also takes, `utils::cancel_current_operation`) | same 833 ms gap | both fade together (within one frame) |
| Text inserted (`compare-text.mp4`), one English clip from the private test-voices corpus | the circle goes at the stop, because `main` shows it only while recording; the pill fades after the paste | unchanged: no circle is left when the overlay hides |
| Error message ending (`compare-error.mp4`, `HANDY_FORCE_TRANSCRIPTION_FAILURE=1`) | the circle goes at the stop; the « Transcription failed » pill fades after 2.5 s | unchanged |

Cause: only `.recording-overlay` (the pill) had the opacity fade. The circle is a sibling with no fade, so it stayed opaque until the native window hide, 1.1 s after `hide-overlay`. The fix moves the fade to the common parent, so one class change fades both. PR #102 keeps the circle up while transcribing and post-processing. On build #129, which includes #102, the text-inserted exit therefore had the same gap. This fix covers it, because the circle sits under the same parent. #102 does not show the circle in the error states.

## Not driven here

- The Escape key itself: the global shortcut does not work for a Wayland client in nested GNOME. `--cancel` runs the same cancel function.
- macOS rendering (Pierre's Mac, tier 3/4).
- The text-inserted exit with the circle still up: that needs #102 on top of this branch.

No capture shows dictated text. The corpus was cloned into a mode-700 temp dir listed in each run's ledger and deleted by Cleanup.
