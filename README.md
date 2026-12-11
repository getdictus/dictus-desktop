# Proofs for PR #121 (issue #119, system audio capture spike)

Evidence only. This branch is never merged.

- `linux-620s.png`: Linux, idle host, 620 s. Each track's waveform and level, and its first 40 s.
- `linux-660s-under-load.png`: Linux, 660 s, while the Windows VM booted on the same host.
- `windows-vm-600s.png`: Windows 11 VM, 600 s. The loopback track holds the played feed. The VM microphone has no input, so `me.wav` is silent.
- `macos-600s.png`: macOS 27.2.1 on a MacBook Pro M1, built-in microphone and speakers, 600 s. The first 357 s of each track are silence padding: the recorder waited for the Microphone prompt. The loopback track holds the 3 kHz markers; the microphone hears them through the room.
- `windows-vm-mic-denied.log.txt`: the error the spike gets when microphone access is denied.
- `*.json`: `timing.json` (without the 10 s checkpoints) and `analysis.json` of each run.

No audio file and no transcript is stored here.
