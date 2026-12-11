# System audio capture spike (issue #119, step 1)

This crate is a throwaway test tool. It is not part of the app and is not in any Cargo workspace. It records two tracks at the same time:

- `me.wav`: the default microphone.
- `others.wav`: what the computer plays on its default output device (system audio).

Both files are 16 kHz mono 16-bit PCM, the input format of the transcription engine. Both start at the same moment: the track whose first frame arrives later gets leading silence. `timing.json` holds the start timestamps of each track and the measured drift.

## Usage

```bash
cargo build --release
system-audio-spike record --seconds 600 --out <dir>   # me.wav, others.wav, timing.json
system-audio-spike analyze --dir <dir> [--ref-me a.wav --ref-others b.wav]
system-audio-spike devices
```

`analyze` writes `analysis.json` with:

- The levels of each track.
- The onsets of a 3 kHz marker tone, which measure drift from the audio itself.
- When given the two clips that were played, how strongly each track contains each clip. This is the separation check.

The bench scripts in `bench/` reproduce the tests below:

- `linux.sh` runs a private PipeWire stack with a virtual sink and a virtual microphone.
- `windows-guest.ps1` runs inside the Windows test VM.
- `vm-pull.py` copies results out of the VM.
- `macos.sh` plays a marker on the Mac's speakers, records and analyzes.
- `proof.sh` draws the waveform images.

## Results per OS

| Question                      | Linux                                                         | Windows                                                                    | macOS                                                                              |
| ----------------------------- | ------------------------------------------------------------- | -------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| Mic and system audio together | Works                                                         | Works                                                                      | Blocked at the first-run permission prompts, left unanswered                       |
| API                           | PulseAudio protocol, monitor source of the default sink       | WASAPI loopback on the default render endpoint                             | Core Audio process tap of the default output, in a private aggregate device        |
| Crate                         | `cpal` 0.18.2, feature `pulseaudio` (pure Rust)               | `cpal` 0.18.2, default WASAPI host                                         | `cpal` 0.18.2, default CoreAudio host                                              |
| Permission prompt             | None                                                          | None for loopback. The microphone follows the Windows privacy setting      | Two, for the app that launched the process: Microphone, and System Audio Recording |
| Missing permission detectable | Not applicable                                                | Yes: `Initialize` fails with `E_ACCESSDENIED`                              | Not tested yet                                                                     |
| Drift over 10 min, idle host  | 0 ms at 10 ms resolution (20 markers), 3.1 ms by sample count | Not measured on real hardware. The VM is clean for 250 s, then loses audio | Not measured yet                                                                   |
| Drift under CPU load          | 70 ms (markers), 80 ms (sample count)                         | Up to 2.7 s in the VM                                                      | Not measured yet                                                                   |
| Headphones vs speakers        | Not testable on this bench                                    | Not testable in the VM                                                     | Not tested. Only the built-in speakers were connected                              |
| Usable "Me" / "Others" text   | Not run. Separation check passes                              | Not run                                                                    | Not run                                                                            |

### Linux

**What works.** cpal 0.18 added a PulseAudio host that is written in pure Rust (the `pulseaudio` crate). It needs no `libpulse` or `libpipewire` headers, so it builds on a machine without audio dev packages. PipeWire desktops serve the same protocol through `pipewire-pulse`. "Others" is the source named `<default sink>.monitor`. The spike opens it by that name. The real implementation should read `monitor_source_name` from the sink info instead.

**Permission.** None. Any process in the user session can record any monitor source, without a prompt. A Flatpak build would need the PulseAudio socket permission. This is inferred from the Flatpak model and was not tested.

**Build impact.** About 15 more pure-Rust crates: `pulseaudio`, the `futures` family, `mio`, `slab` and a few small ones. No new system library. The binary links `libasound.so.2` as the app does today, because cpal always compiles its ALSA host on Linux. The whole spike is 55 crates and a 3.3 MB release binary.

**Pitfalls found.**

- The `pulseaudio` crate sends an empty auth cookie when `~/.config/pulse/cookie` does not exist, and `pipewire-pulse` rejects it (`AUTH: invalid argument`). `libpulse` creates that file on first use, so most desktops have it, but a fresh user account may not. The real implementation must create it when it is missing.
- cpal's default PulseAudio buffer delivers audio about 2 s at a time, with the first frame 2 to 4 s late. The spike asks for a fixed 20 ms buffer. In the first test, with the default buffer, one track started 2 s late.
- Audio lost under load is silent. During the run under load, cpal reported 0 stream errors, yet the tracks had lost 200 ms and 120 ms. Only the sample count against the wall clock showed the loss.

**Tests.** The bench is a private PipeWire 1.0.5 + WirePlumber + `pipewire-pulse` with its own runtime dir, HOME and D-Bus. It loads no ALSA, Bluetooth or camera monitor, so it never opens a sound card. It has two devices:

- A null sink `spike_speakers`, set as the default sink.
- A virtual microphone `spike_mic`, set as the default source.

`pw-play` plays one corpus clip into the microphone and another into the sink, each looped, with the same 3 kHz marker every 30 s.

| Run                | Length | Own clip (me / others) | Other clip (me / others) | Marker offset           | Drift (sample count) |
| ------------------ | ------ | ---------------------- | ------------------------ | ----------------------- | -------------------- |
| Idle host          | 620 s  | 0.977 / 0.990          | 0.241 / 0.209            | 10 ms, constant (20/20) | max 3.1 ms           |
| Windows VM booting | 660 s  | 0.997 / 0.999          | 0.239 / 0.211            | 10 ms, then 70 ms       | max 80 ms            |

The separation scores are the best correlation of each track's 10 ms loudness envelope with the clip. A track that contains a clip scores near 1. A track that does not scores near 0.2, the level of two unrelated speech envelopes.

The idle result is the expected one. Both streams come out of one PipeWire graph that runs on one clock, so on a single machine PipeWire itself keeps them aligned. This bench proves that the capture path adds no drift. It does not prove that a USB microphone and an HDMI output stay aligned, because PipeWire resamples each device to the graph clock and this bench has no real device.

During the second run, the Windows VM booted on the same host. The private PipeWire has no realtime scheduling (no rtkit on its private bus), so the graph lost cycles. The tracks lost 200 ms and 120 ms, and the marker offset grew from 10 ms to 70 ms. A desktop session with rtkit should do better, but this was not tested.

### Windows

**What works.** cpal opens a loopback stream when an input stream is built on a render device (`AUDCLNT_STREAMFLAGS_LOOPBACK`, `src/host/wasapi/device.rs` in cpal 0.18.2). In the VM, `others.wav` contains the played feed at -27 dBFS, with its markers. `me.wav` is digital silence, because the VM's line-in has no SPICE client feeding it.

**Permission.** No prompt, for either stream. Loopback is not covered by the microphone privacy setting. With "Let desktop apps access your microphone" set to Deny for the user, opening the microphone fails with `Failed to initialize audio client: Access is denied` (`E_ACCESSDENIED`, 0x80070005). The app can show a message that points to the setting. The spike stops at that error, so it did not check that loopback still works while the microphone is denied.

**Build impact.** Nothing beyond cpal, which already uses the `windows` crate. The test binary was cross-built on Linux for `x86_64-pc-windows-gnullvm` with a portable llvm-mingw 20261117 (2.3 MB, imports only system DLLs). The app's CI builds with MSVC. The WASAPI code is the same.

**Tests.** VM `dictus-win`, Windows 11 on QEMU, with an ich9 HD Audio device and a SPICE audio backend with no client attached. The VM was restored to `clean-no-vcredist` before the run and again after. The spike and a `SoundPlayer` that played the feed ran as the interactive user `dictus`.

| Run                    | Length | Discontinuities (me / others) | Audio lost (me / others) | Drift between tracks     |
| ---------------------- | ------ | ----------------------------- | ------------------------ | ------------------------ |
| 10 ms fixed buffer     | 20 s   | 36 / 43                       | 1.7 s / 1.6 s            | 29 ms                    |
| Default buffer         | 20 s   | 15 total                      | 0.16 s / 0.14 s          | 0.25 ms                  |
| Default buffer         | 600 s  | 342 / 311                     | 16.6 s / 18.7 s          | max 2.7 s                |
| Microphone access Deny | 15 s   | Not applicable                | Not applicable           | `E_ACCESSDENIED` on open |

For the first 250 s of the long run, both tracks followed the wall clock within 15 ms and each other within about 2 ms. After that, the guest's audio engine lost audio on both endpoints. The markers in `others.wav` confirm that this audio is missing from the file, not miscounted. Their spacing is 30.0 s at first, then 24 to 29 s, and one marker falls into a gap. This most likely measures the emulated sound card and the guest, not WASAPI on real hardware. Windows drift therefore still needs a run on a real PC with a USB microphone.

Two lessons hold whatever the cause:

- WASAPI reports each discontinuity, and cpal passes it on as a stream error. On WASAPI, cpal's default buffer is the right choice. A fixed buffer equals one 10 ms device period and overruns in the VM.
- A track built by appending samples loses its place on the timeline at each discontinuity.

Microsoft documents that a loopback stream receives no packets while nothing plays on the endpoint. This spike always played sound, so that case was not tested. It is a second reason to place audio on the timeline by its capture time.

### macOS

**Status.** The code is written and builds, but no recording has been made yet. Both captures stop at a first-run permission prompt, and on this shared Mac the prompts were left unanswered on purpose. The drift and level results wait for those two answers. `bench/macos.sh` runs the 10-minute test in one command once they are given.

**What is in place.** cpal 0.18.2 opens the system audio the same way as on Windows: an input stream built on the default output device. Inside cpal (`src/host/coreaudio/macos/loopback.rs`), this creates a Core Audio process tap of all processes on that device. The tap is wrapped in a private aggregate device, and the stream reads from it. This needs macOS 14.6 or later. The test Mac is a MacBook Pro M1 on macOS 27.2.1, with the built-in microphone (44.1 kHz mono) and the built-in speakers (44.1 kHz stereo). No other crate and no Swift or Objective-C code is needed: cpal already depends on the `objc2` Core Audio bindings.

**Permission.** macOS asks for two separate permissions. Both go to the "responsible" app, the one that launched the process, not to the binary itself. In the test, macOS named T3 Code, the app hosting the shell. From Terminal, the prompts name Terminal. In Dictus, they will name Dictus.

| Capture      | TCC service               | Seen in the TCC log                                                  |
| ------------ | ------------------------- | -------------------------------------------------------------------- |
| `me.wav`     | `kTCCServiceMicrophone`   | Prompting request when the built-in microphone is opened             |
| `others.wav` | `kTCCServiceAudioCapture` | Prompting request (`preflight=no`) when cpal creates the process tap |

The tap does not use the Screen Recording permission (`kTCCServiceScreenCapture`). The responsible app already had Screen Recording, and macOS still asked for System Audio Recording. The exact wording of the two dialogs was not captured.

**Pitfalls found.**

- **Opening a stream blocks until the user answers.** `build_input_stream` does not return while a prompt is open. For the microphone, it waits inside `AudioUnitSetProperty` on a call to `coreaudiod`. For the tap, it waits while the tap is created. A tap-only probe waited more than 40 s without an error. The real implementation must open both streams off the UI thread. It should ask for both permissions explicitly before the first recording, for example in onboarding, rather than at the moment a meeting starts.
- **cpal taps the output only when that device has no input.** On a device that has both, such as some USB or Bluetooth headsets, cpal opens the device's own input instead of creating a tap. `others` would then record a second microphone. The spike refuses such a device with an error. The real implementation must create the tap itself for those devices, or check before opening.
- **cpal sets the device's physical format to the stream config.** Opening the tap with any rate other than the output's own would change the rate the speakers play at. The spike opens it with `default_output_config()`.
- A tap reports no "permission denied" error to cpal. Whether a refusal gives silence or an error is the next thing to check, along with how the app can read the state beforehand. `AVCaptureDevice.authorizationStatus(for: .audio)` covers the microphone. No public status call for System Audio Recording was found in this spike.

**To finish on the Mac.** Answer the two prompts, then run:

```bash
cargo build --release
bench/macos.sh target/release/system-audio-spike 600 <out-dir>
```

The script plays only a short 3 kHz beep every 30 s through the speakers, at low volume, and prints the levels and the marker drift. Then run it once more with both permissions denied in System Settings, to record what a refusal returns.

### Headphones vs speakers

Neither bench has an acoustic path, so this was not tested. With speakers, the microphone picks up the other participants, and "Me" contains their voices at a lower level, delayed by the room. With headphones, "Me" stays clean. Pierre should check this on his own machine (tier 4). If the bleed is a problem, "others" is a ready reference signal for echo cancellation.

### Transcription

Not run. It needs the app's engine, which lives in `src-tauri/`, and this spike stays out of that directory. The files are in the engine's input format. On Linux, the separation scores above show that each file holds only its own speaker. Transcribing each track is left to the first app step or to Pierre's test.

## Recommendation for the real implementation

1. **Use cpal 0.18 on all three OS.** `others` is the loopback of the default output: the monitor source on Linux, WASAPI loopback on Windows, the process tap on macOS 14.6+ (the code path is in place; recording waits for the permission prompts). This is one code path, with no extra native binding. The app is on cpal 0.16 today, so the upgrade is its own PR, after #90 and #102 land, because it touches the current recorder.
2. **Place samples on a shared timeline by capture time, not by count.** Pad with silence when a stream reports a discontinuity, when its capture timestamps jump, or when loopback goes quiet because nothing plays. Store each track's start time, as `timing.json` does.
3. **Linux.** Ask for a fixed buffer of about 20 ms. Create `~/.config/pulse/cookie` when it is missing. Watch the sample count against the clock, because audio lost here raises no error.
4. **Windows.** Keep cpal's default buffer. Map `E_ACCESSDENIED` on the microphone to a message that opens Settings, Privacy, Microphone.
5. **macOS.** Ask for Microphone and System Audio Recording explicitly before the first meeting, and open both streams off the UI thread, because opening blocks until the user answers. Declare a usage string for each permission in `Info.plist`. When the default output also has an input, create the tap directly instead of relying on cpal.
6. **Before committing to the 100 ms target, measure drift on real hardware:** a Windows PC with a USB microphone, and Pierre's Mac. Both benches here share one clock for both tracks (Linux) or have an unreliable emulated sound card (Windows VM).
7. **Recommend headphones in the meeting mode UI first.** Add echo cancellation only if Pierre's test shows the bleed hurts transcription.
