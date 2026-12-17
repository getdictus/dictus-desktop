# Proofs for PR #112: empty-capture diagnostic in the overlay pill

These captures come from the combined test branch, draft PR #129 (DO NOT MERGE), at commit `131fe17b667e70140acbdb5523ef6d32ad44ff0b`. That commit contains #112 at `539e5987` merged with #90, #102 and #120. The packages come from `pr-test-build.yml` run [50132950460](https://github.com/getdictus/dictus-desktop/actions/runs/50132950460), taken by the verify-dictus-desktop skill on 2026-12-17.

- Linux: `Dictus_0.3.1_amd64.deb` (ubuntu-22.04 artifact), sha256 `ff6720931d48941258ef49cba4a0e73fa541a1f907dcab52d9c411e2b4fe81b8`.
- Windows: `Dictus_0.3.1_x64-setup.exe` (NSIS), sha256 `55e40c3b7f2cd92ed7ac6748e2db01d283f5a62fa6ec81a6300fa77a352a8125`.

Recording is started and stopped with `dictus --toggle-transcription`, a second instance handed to the running app. The shortcut keys were not used.

## Linux, tier 1 (Xvfb, openbox, private PipeWire virtual microphone)

Setup:

1. Overlay Position set to Bottom in Settings > Advanced; it is None by default on Linux (`linux-01`).
2. The main window was closed with Alt+F4, so it hides to the tray. An xterm was then clicked to put it in front (`linux-02`).
3. Parakeet V3 was seeded as the only model.

| Case | Input | Result | Captures |
| --- | --- | --- | --- |
| Muted microphone | 2.7 s, nothing played (the virtual source outputs zeros) | pill « No audio captured », gone in the capture 4.5 s after the stop | `linux-03`, `linux-04`, `linux-05` |
| Noise, no speech | 3.4 s of pink noise | pill « No speech detected » | `linux-06` |
| Brief tap | stop right after start (85 ms of audio) | no message: at 0.6 s only the recording pill's cancel button, still fading out; at 1.5 s nothing | `linux-07`, `linux-08` |
| Normal dictation | one short French clip from the private test-voices corpus | `JOURNEY dictation fr-03-shopping PASS wer=0.000`; 71 characters pasted into the xterm; no empty-capture warning | none (no capture after a corpus dictation) |

The X11 active window (`_NET_ACTIVE_WINDOW`) was the xterm before, during and after every case. The Dictus main window stayed unmapped throughout.

Log lines:

```
Recording stopped and samples retrieved in 99.439592ms, sample count: 0, raw_chunks=64 raw_ms=2730 peak=0.000000 rms=0.000000 speech_frames=0 noise_frames=92
[WARN] Recording produced no audio samples (Silence: raw_chunks=64 raw_ms=2730 peak=0.000000 rms=0.000000 speech_frames=0 noise_frames=92); skipping persistence
Recording stopped and samples retrieved in 103.104637ms, sample count: 0, raw_chunks=79 raw_ms=3370 peak=0.059376 rms=0.013479 speech_frames=0 noise_frames=113
[WARN] Recording produced no audio samples (NoSpeech: raw_chunks=79 raw_ms=3370 peak=0.059376 rms=0.013479 speech_frames=0 noise_frames=113); skipping persistence
Recording stopped and samples retrieved in 133.593899ms, sample count: 0, raw_chunks=2 raw_ms=85 peak=0.000000 rms=0.000000 speech_frames=0 noise_frames=4
[DEBUG] Recording produced no audio samples (TooShort); skipping persistence
```

## Windows, tier 2 (VM `dictus-win`, clean snapshot `clean-no-vcredist`)

Setup:

1. NSIS install as user `dictus`.
2. Dictus started with `--start-hidden`, so the main window was never shown. Overlay Position was Bottom, the Windows default.
3. Notepad was started from a scheduled task. No model was installed.
4. The VM's line-in is QEMU SPICE audio, which delivers zeros.

| Case | Input | Result | Captures |
| --- | --- | --- | --- |
| Muted microphone | 2.8 s of zeros from the line-in | pill « No audio captured », fading 3 s after the stop, gone in the capture 5 s after it | `windows-02`, `windows-03`, `windows-04` |
| Brief tap | two toggles back to back (10 ms of audio) | no message; the first capture, 2 s after the tap, shows no pill | `windows-05` |

The foreground window was logged every 200 ms by a hidden PowerShell script, using `GetForegroundWindow`. It never changed during either case. It stayed on `explorer`, because Notepad started from a scheduled task did not receive the foreground.

```
Recording stopped and samples retrieved in 43.4603ms, sample count: 0, raw_chunks=280 raw_ms=2844 peak=0.000000 rms=0.000000 speech_frames=0 noise_frames=95
[WARN] Recording produced no audio samples (Silence: raw_chunks=280 raw_ms=2844 peak=0.000000 rms=0.000000 speech_frames=0 noise_frames=95); skipping persistence
Recording stopped and samples retrieved in 40.8469ms, sample count: 0, raw_chunks=1 raw_ms=10 peak=0.000000 rms=0.000000 speech_frames=0 noise_frames=0
[DEBUG] Recording produced no audio samples (TooShort); skipping persistence
```

## Not tested

- **Windows:**
  - noise without speech and a normal dictation, because the VM has no audio source other than zeros;
  - focus with a real app in front, because Notepad never became the foreground window.
- **Windows tap:** the first 2 s after the tap were not captured.
- **Linux:** a real microphone or OS-level mute; the virtual source's zeros stand in for a muted microphone.
- **Shortcut keys:** the global shortcut and Push To Talk keys, on any platform.
- **macOS:** not tested.
- **Microphone stopped responding:** the stalled-microphone pill from #102 was not exercised in this run.
