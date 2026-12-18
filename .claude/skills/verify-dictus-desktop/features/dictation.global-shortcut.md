# Dictation from a global shortcut

The desktop's way to dictate: a global shortcut (default Ctrl+Space on Linux and Windows, Alt+Space on macOS) starts recording from any app, a second press (or release, in Push To Talk) stops it, the active model transcribes and the text is pasted into the focused app. A cancel shortcut drops the recording. The recording overlay shows the state, with a cancel button that also works while the audio is transcribed and post-processed. The tray icon and the CLI (`--toggle-transcription`, `--cancel`) are the other entry points.

- **ID:** `dictation.global-shortcut` _(desktop-only; the desktop counterpart of the mobile `dictation.keyboard` / `dictation.in-app`)_
- **Desktop status:** present
- **Tiers:** 1 (settings, shortcut editing, a real dictation through the CLI and a virtual microphone: journey `dictation.corpus`, and its paste into a terminal and a GTK field on X11: journey `dictation.paste`), 3 (macOS paste and accessibility), 4 (real voice, paste feel)
- **Screens:** `app.settings.general`, `overlay.recording` — see [screens.md](screens.md)

## Sub-features

- `dictation.start` / `dictation.stop`: the Transcribe Shortcut toggles recording. — present
- `dictation.cancel`: the Cancel Shortcut, active while recording; the overlay's cancel button and the tray's « Cancel » also while transcribing and post-processing (#27), where the result is discarded: nothing pasted, no History entry, the recording deleted. — present
- `dictation.stall-recovery` _(desktop-only)_: when the microphone stops delivering audio (a Bluetooth headset changing route), stopping returns within about 2 s, shows « Microphone stopped responding » in the overlay and a toast, and the next recording opens a fresh stream (#27). — present
- `dictation.push-to-talk` _(desktop-only)_: « Push To Talk » (on by default) records while the keys are held. — present
- `dictation.shortcut-edit` _(desktop-only)_: click the shortcut chip, « Press keys… », the new chord is saved; the ↻ button resets it. — present
- `dictation.status`: the recording overlay (« Overlay Position » in Advanced; off by default on Linux). — present
- `dictation.paste` _(desktop-only)_: « Paste Method », « Typing Tool » (shown for Direct only), « Clipboard Handling », « Auto Submit » in Advanced → Output. A new install pastes with « Clipboard (Shift+Insert) » on X11 (#95), with « Direct » on Wayland, with Ctrl+V/Cmd+V on Windows and macOS; a stored method is never changed. — present
- `dictation.cli` _(desktop-only)_: `--toggle-transcription`, `--toggle-post-process`, `--cancel` on a running instance. — present
- `dictation.transcribe` _(desktop-only)_: the recording goes through VAD and the active model, the text lands in History. — present
- `dictation.empty-capture` _(desktop-only)_: a held recording that keeps no audio tells why (#8). Only silence from the microphone (peak under -80 dBFS) for 1 s or more: overlay pill « No audio captured ». Sound but no speech for 1 s or more: pill « No speech detected ». Under 1 s with no speech, silent or not, is a tap and shows nothing. The same pills show when noise, a click or the start sound passes the VAD and the engine returns no words (log WARN `Transcription heard no words`): with a real microphone this is the usual path, not the empty capture (#112 on macOS). The pill shows with the main window closed, does not take focus and leaves after 2.5 s; a dictation started before that keeps its own pill. With Overlay Position « None » (the Linux default) there is no pill. The main window, when open, also shows a toast with the detailed message. The log line `sample count: N` carries `raw_chunks`, `raw_ms`, `peak`, `rms`, `speech_frames`, `noise_frames`, and an empty recording logs a WARN with them. — present
- `dictation.spoken-punctuation` _(desktop-only)_: dictated cues become marks in every transcript, with no LLM and no setting (#26). French: « virgule », « point », « point d'interrogation », « point d'exclamation », « point-virgule », « retour à la ligne » / « à la ligne » / « nouvelle ligne », « nouveau paragraphe », « point à la ligne ». At the start of a sentence, the unaccented « A la ligne » that Whisper writes counts too; elsewhere « a la ligne » is the verb and stays. English: comma, period, full stop, question mark, exclamation mark/point, semicolon, new line, new paragraph. A cue right after an article, a number or a noun modifier stays a word (« un point de vue », « a period of time »). No colon, no parentheses. The rule table is the test table in `src-tauri/src/spoken_punctuation.rs`. — present

## How to get to it (user POV)

1. Press Ctrl+Space (Alt+Space on macOS) anywhere, speak, release (Push To Talk) or press again.
2. Change the shortcut: General → « Transcribe Shortcut » chip.
3. From a terminal: `dictus --toggle-transcription`.

## Driving it with x.py

**Real dictation, journey `dictation.corpus`** (proven 2026-11-18 on `main`, see `../SKILL.md` → Dictation with the test-voices corpus). It drives `dictation.start`, `dictation.stop`, `dictation.cli` and `dictation.transcribe`; not the shortcut keys, not paste.

Preconditions: network for `gh` (private repo `getdictus/dictus-test-voices`) and, the first time, for the model cache; nothing else, `run.sh` launches with `--model parakeet-tdt-0.6b-v3 --mic`.

- **One clip, or every French clip.** `helpers/run.sh dictation --no-build -- fr-03-shopping` or `-- all-fr`: launch, Doctor, journey, Cleanup in one process.
- **Start.** `helpers/cli.sh --toggle-transcription` (a second `dictus` in the run's isolated environment, handed to the running one over the private D-Bus); log `TranscribeAction::start called`; `helpers/mic.py <scratch> link` connects the virtual source to the app's capture stream.
- **Speak.** `helpers/mic.py <scratch> play <clip.wav>` writes the clip into the virtual source in real time.
- **Stop.** `helpers/cli.sh --toggle-transcription` again; a new row in the isolated `history.db`.
- **Proof.** One line per clip, `JOURNEY dictation <id> PASS wer=… wer_sp=… … gate=… stop_to_text_ms=… transcribe_ms=…` (a `short` clip is gated on WER ≤ 0.25, every clip on a complete capture; the long code-switched clip reports its WER only, see `../SKILL.md`), the summary `JOURNEY dictation all-fr PASS 5/5 …`, `LEAK CHECK OK` in `report.txt`, and `20-dictation-ready.png` (General page, the seeded model in the footer, before any dictation).

**Overlay, cancel while transcribing, stalled microphone (#27).** Proven 2026-11-24, runs `20261124-212602-tier1-before-main-6947493` (main) and `20261124-212939-tier1-after-branch-6947493` (the fix), `--model turbo --mic`. Whisper Turbo on the debug .deb transcribes a 4 s clip in about 80 s on this CPU, which leaves time to capture and click.

- **Show the overlay.** `helpers/nav.sh advanced`, `helpers/x.py click 534 195` (« Overlay Position »), `helpers/x.py click 468 254` (« Bottom »); `overlay_position` becomes `bottom` in the isolated `settings_store.json`.
- **Find and capture it.** `xwininfo -root -tree | grep '"Recording"'` gives the overlay window: 400x200 at `+490+776` on the 1280x900 Xvfb, so only the top 124 px are on screen. Capture that part with `ffmpeg -f x11grab -video_size 400x124 -i :N+490,776`. `shot.sh` captures the main window only. Without a compositor the transparent parts are black, and a hidden overlay stays mapped with empty content.
- **Cancel while transcribing.** Start, play a clip and stop as in the corpus journey; once the log has `Starting async transcription task`, click the ✕ at window-relative (349, 42), i.e. `helpers/x.py click 839 818 --abs`. Proof: `Initiating operation cancellation`, then when the engine returns `Dictation cancelled during transcription; discarding the result`, no `Text pasted`, no new row in `history.db`, nothing new in `recordings/`.
- **Stalled microphone.** Start a recording, play a clip, then pause the run's private PipeWire (`kill -STOP <pid>`, pid from `PIPEWIRE=` in `run.env`, as a plain top-level command) and stop. Proof: `No EndOfStream from the audio callback within 2s: stream stalled`, `Recording could not be retrieved after 2.0…s`, the « Microphone stopped responding » pill and toast. Resume with `kill -CONT <pid>` before anything else (Cleanup cannot stop a paused process cleanly); the next dictation must then reach `Text pasted` and a History row. On `main` the same stop waits until PipeWire is resumed (40 s in the before run), and every press meanwhile logs `Ignoring press for 'transcribe': pipeline busy`, `--cancel` included.

**Paste, journey `dictation.paste`** (proven 2026-11-24 on `fix/95-x11-long-paste`, #95). One corpus dictation pasted into an xterm, one into a `zenity --entry` (GTK), with the paste method the install has. While each insertion runs, a second recording is started and then cancelled.

Preconditions: as `dictation.corpus`; `xterm`, `zenity` and `xclip` on the machine (already there). `run.sh` launches with `--model parakeet-tdt-0.6b-v3 --mic`.

- **Run it.** `helpers/run.sh paste --no-build` (default clip `en-long-01-workday-retry-fix`, 248 words), or `--deb <file>` to compare two builds.
- **Targets.** The xterm (`-T dictus-paste-terminal`, right of the Dictus window) runs `helpers/paste.py counter`, which reads its tty raw and records only the character count and the first and last arrival times. The zenity entry prints its text to `wc -m`. `x.py move` puts the pointer on the target: with no window manager, keys go to the window under the pointer.
- **Clipboard.** Sentinels go on the clipboard and the primary selection (`xclip`) before the dictation and are read back 1 s after the paste.
- **Another paste method.** Change it in the UI first: `launch.sh --deb <f> --model parakeet-tdt-0.6b-v3 --mic <label>`, `nav.sh advanced`, `x.py click 528 326` (Paste Method), `x.py click 449 385` (« Direct »), check `paste_method` in the isolated `settings_store.json`, then `journey-paste.sh` and `cleanup.sh`.
- **Proof.** Per target `JOURNEY paste <terminal|gui> <clip> method=… chars_expected=N chars_received=N insert_ms=N arrive_ms=N next_rec_ms=N clipboard=… primary=…`, then `JOURNEY paste <clip> PASS 2/2` (every character arrived in both targets), `LEAK CHECK OK`, and `app-file.log` (the app's own log, no transcript since #83) with the timings.

Measured 2026-11-24, debug .deb, 1317 characters: `main` (Direct) 19.5 s to type, next recording after 19.4 s; Shift+Insert 0.26 s, next recording after 0.17 s, clipboard and primary restored; Direct on the fix 19.5 s to type, next recording after 0.18 s.

**Settings and the shortcut.** Not yet run end to end (2026-11-17): coordinates come from the tier-1 captures in `../screens/`; the first run that drives this recipe confirms or fixes them.

Preconditions: `READY`, then `journey-onboarding.sh` → `PASS` (a model is needed). Log `Shortcuts initialized successfully`.

- **See the binding.** `helpers/nav.sh general`; `helpers/evidence.sh 20-shortcut-general`: « Transcribe Shortcut » shows « Ctrl + Space », « Push To Talk » on.
- **Edit the shortcut.** `helpers/x.py click 561 59` (the chip) → « Press keys… »; `helpers/x.py key ctrl+alt+d`; the chip shows the new chord and `settings_store.json` (isolated) changes its `bindings.transcribe`. Reset with `helpers/x.py click 634 59`.
- **Start a recording with the shortcut.** `helpers/x.py key ctrl+space` reaches the app's global shortcut on the Xvfb display (inferred from the X11 grab, not yet observed). Not driven yet: the journey above starts recordings through the CLI.
- **Proof.** Before/after captures of the chip and the `bindings` value in `<name>.state.txt`.

## Gotchas

- Without `--mic` the isolated session has no PipeWire: recording fails with no input device, and the microphone list shows « Default » only. With `--mic` the app records from ALSA `default`, which reaches the run's private PipeWire.
- Never capture the History page, the clipboard or the window after a corpus dictation: the transcript of a private clip would land in the evidence. Since #83 the app's log holds only the transcript's length, unless Debug → « Log transcripts » is on; `journey-paste.sh` copies it into the run dir and the leak check reads it. The paste videos are pixelated for the same reason, and the terminal counter does not echo.
- The first clip of a run waits for the model to load (Parakeet V3: a few seconds, `MODEL LOADED (took Nms)` in `report.txt`), so its `stop_to_text_ms` is not inflated by the load.
- Never send the shortcut to a display other than the run's: on Pierre's desktop it would start his real Dictus.
- Paste needs a target window under the pointer: `journey-paste.sh` opens an xterm and a zenity entry on the run's display. The Dictus window itself has no focused field.
- In the private PipeWire a second capture stream stays in `AudioRecorder::open` until `mic.py link` connects it (no session manager). `journey-paste.sh` links the next recording too; without that, `Recording started` never comes.
- Silence on tier 1: set Overlay Position to Bottom (Advanced), start a recording with `--mic`, play nothing and hold it over 1 s; the private PipeWire source outputs zeros (pill « No audio captured »). A capture of the overlay needs the whole display, not `shot.sh`, which crops to the main window. On tier 2 the VM's line-in is QEMU's SPICE audio, which delivers zeros while no SPICE client sends audio; the endpoint mute and level are not applied by the emulated HDA (#8 diagnostic).
- Spoken punctuation runs on every transcript, corpus clips included: a clip that says « virgule » or « point » outside a noun group now gets a mark where its reference text has the word, which moves its WER. Read such a change against the rule table before calling it a regression.
- Pipe `xclip -i` to `/dev/null`: it forks a server that keeps the caller's stdout open until the display dies.
