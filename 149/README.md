# Proofs for #149: a cancel sent at the moment of the press

Fix `824b06a6e6483e8587a0989dc88bb339ff8c802e`, test commit `520d0e7`, on `941137ba96eb41b3a23158bf336919319a9daf8e`.

Linux, Xvfb with a private D-Bus, PipeWire graph and empty home, on-demand microphone. No delay added in the app. 10 attempts per delay (more where a series was repeated). For each attempt: press, cancel received and completed, recording started (app log); the app's capture stream 2 s later (PipeWire graph); characters that reached a terminal, History rows and files in `recordings/`. In every cancel series: nothing pasted, no History row, no file. The one character counted in the Escape toggle series is the Escape key itself, which goes to the terminal.

Attempts where the microphone was still on 2 s after a cancel that Dictus received after the press:

| Series (Linux, debug builds; v0.3.1 is the release) | Delay | v0.3.1 | `main` (`f2e7994`) | #143 before (`941137ba`) | #143 after (`824b06a`) |
| --- | --- | --- | --- | --- | --- |
| Signal, then D-Bus cancel | 0 ms | 10 of 10 | 20 of 20 | 10 of 10 | **0 of 10** |
| | 5 ms | 0 of 10 | 2 of 20 | 3 of 10 | **0 of 10** |
| | 10 ms | 0 of 10 | 0 of 20 | 1 of 10 | **0 of 10** |
| | 20, 40, 80, 150 ms | 0 of 40 | 0 of 80 | 0 of 40 | **0 of 40** |
| Same, right after a Smart Mode | 0 ms | - | - | 10 of 10 | **0 of 10** |
| Shortcut, then D-Bus cancel | 0 ms | - (10 apart) | 1 of 1 (19 apart) | 1 of 1 (9 apart) | - (10 apart) |
| | 5 ms | - | 1 of 1 (9 apart) | - | **0 of 3** (7 apart) |
| | 10 ms | 1 of 1 (9 apart) | 4 of 10 (10 apart) | 1 of 2 (8 apart) | **0 of 2** (8 apart) |
| | 20 ms | - | 1 of 3 (7 apart) | - | **0 of 2** (8 apart) |
| | 40 ms | 0 of 10 | 1 of 36 (4 apart) | 1 of 9 (1 apart) | **0 of 23** (7 apart) |
| | 80 ms | - | 0 of 30 | - | **0 of 29** (1 apart) |
| | 150 ms | - | 0 of 10 | - | **0 of 10** |
| Shortcut, then Escape (toggle and hold) | 0 to 1000 ms | no cancel received (152) | no cancel received (152) | no cancel received (152) | no cancel received (152) |

"Apart": Dictus logged the cancel before it had seen the key, so for the app there was no press to cancel yet, and the recording starts. The fix does not change this case. The app's own log shows the order (`proofs/137`, `149/log-order.txt`). It happens on every version, up to 40 ms after the key, and once at 80 ms on the fixed build, when the app saw the key only after 299 ms; 20 more attempts at 80 ms on each of `main` and the fixed build gave none. In one of the 7 apart at 40 ms the start was still undone.

Escape never cancels on Linux, at any speed: Dictus does not register it there. That is unchanged.

The machine is shared and its load varied. A slow start widens the window, which is why `main` also misses at 5 ms in its second series.

On the fixed build (`runs/fix-after.json`): press, cancel, press again 50, 100, 300 or 1000 ms later records 20 of 20; cancel while idle, then press records 5 of 5; 3 normal dictations each pasted their text, with one History row and one WAV.

Not measured in the app: system audio mute (off in these runs; covered by the unit tests of `RecordingLifecycle::cancel`), macOS, Windows, Wayland shortcuts.

- `red-tests.txt`: the three new tests on the behaviour of `941137ba` (0 passed, 3 failed)
- `full-cargo-test.txt`: full `cargo test` on `824b06a` (286 passed)
- `log-order.txt`: app log lines, before, after, and the case counted apart
- `runs/`: one JSON record per attempt and a summary per series. The first `main` and #143 summaries do not split the "apart" case; the JSON times do.
