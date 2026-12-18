# Meeting recording, two tracks

Experimental, behind a switch that is off by default. On the Debug page, « Meeting recording (experimental) » shows « Meeting recorder »: « Start » records two tracks side by side, « Me » (the default microphone) and « Others » (what the computer plays on its default output), into `<app data>/meetings/<YYYY-MM-DD_HH-MM-SS>/` as 16 kHz mono WAV chunks of 60 s (`me-000.wav`, `others-000.wav`, ...) plus `meeting.json`. While recording, a red dot, « Recording » and a timer are shown, with one level bar per track. « Stop », leaving the page, turning the switch off or quitting the app stops it; closing the window only hides it and the recording goes on. Nothing leaves the machine. Issue #123, step 2 of #119.

- **ID:** `meeting.two-tracks` _(desktop-only)_
- **Desktop status:** partial: Debug page only, behind an off switch; no overlay, no transcription yet
- **Tiers:** 1 (switch, Start/Stop, files; « Me » with `--mic`, « Others » needs a sink), 3 (macOS permissions and the system audio tap), 4 (a real call)
- **Screens:** `app.settings.debug` — see [screens.md](screens.md)

## Sub-features

- `meeting.switch`: « Meeting recording (experimental) » switch, stored in the webview's `localStorage` (`dictus.flags.meetingRecording`), off by default. — present
- `meeting.record`: « Start » / « Stop », timer, a level per track, the folder path, lost audio and stream errors per track. — present
- `meeting.files`: 60 s WAV chunks per track, header rewritten every second, `meeting.json` with the final report. — present
- `meeting.preflight`: refusal under 500 MB free; « Opening ... did not finish within 30 s » when a permission prompt is not answered (macOS). — present
- `meeting.overlay`: meeting mode in the recording overlay. — absent (next step)
- `meeting.transcript`: transcription of each track, « Me » / « Others » view. — absent (next steps)

## How to get to it (user POV)

1. Ctrl+Shift+D (Cmd+Shift+D on macOS) → sidebar « Debug » → « Meeting recording (experimental) » on → « Meeting recorder » → « Start ».

## Driving it with x.py

Not yet run end to end on tier 1 (2026-12-14). The macOS path was proven without the app by `cargo run --example meeting_capture` (PR of #123).

Preconditions: `READY`, `journey-onboarding.sh` → `PASS`, launched with `--mic` for a « Me » level.

- **Turn it on.** `helpers/x.py key ctrl+shift+d`; `helpers/nav.sh debug`; scroll to the end; click the « Meeting recording (experimental) » switch; capture: « Meeting recorder » and « Start » appear.
- **Record.** Click « Start »; `helpers/mic.py play <clip>`; capture: red dot, « Recording », timer, « Me » bar moving.
- **Stop.** Click « Stop »; capture « Last recording: ».
- **Proof.** Captures, and the files in the isolated data dir: `meetings/<stamp>/me-000.wav`, `others-000.wav`, `meeting.json` with `"finished": true`.

## Gotchas

- Tier 1 has a virtual source but no sink: « Others » opens the monitor of the default sink, so without a null sink in the private PipeWire it fails with « No default device for Others ».
- Leaving the Debug page stops the recording, by design: drive the whole journey on that page.
- A track that runs ahead of the clock (a device clock slightly fast) has its surplus dropped after 1 s; this is logged as `meeting: dropped ... ms`, not shown in the panel.
- macOS asks for Microphone and System Audio Recording for the app that launched the process. Never answer a prompt during a run: report it.
- Windows loopback delivers nothing while nothing plays; that time is counted in « ms lost » for « Others ».
