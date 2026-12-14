# Proofs for #124 (meeting recording, step 2 of #119)

Recorded on an M1 (macOS 27.2) with `cargo run --example meeting_capture`, which drives the same `MeetingRecorder` as the app's commands, outside the app and its data. No PNG.

- `macos-60s.json`: 60 s, `afplay` playing a 1 kHz beep every 5 s through the speakers. Both tracks 60.232 s (963,705 samples: one 60 s chunk + 3,705), 0 ms lost, 0 stream errors, devices opened in 374 ms, all 12 beeps in both tracks with Me − Others constant at +50 ms (the acoustic path from speaker to mic plus device latency).
- `macos-open-5x3s.json`: 5 starts of 3 s: both devices opened in 253 to 308 ms every time, equal lengths, nothing lost.
- `macos-60s-first-run.json`: history, the first run before the start settling window (Me shifted 225 ms).

Paths under the scratch folder are replaced with `<scratch>`.
