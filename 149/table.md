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
