# Proofs for the review of #143 at `824b06a`

Head: `fbad717d7f0b3297b37be3c928f72a51aa1fdcb8`. All five findings were true.

| Finding | Test (red on the behaviour of `824b06a`, green on the head) |
| --- | --- |
| 1. Epoch read after the input was received | `cancel_while_a_received_signal_is_resolved_keeps_it_from_recording`, `cancel_while_a_received_key_press_is_resolved_keeps_it_from_recording`, `cancel_before_the_signal_thread_wakes_up_keeps_it_from_recording` |
| 2. Cancel published, then applied | `cancel_resumed_after_a_newer_press_leaves_its_recording_alone`, `press_during_the_cancel_of_a_recording_starts_a_new_one` |
| 3. A cancelled press debounces the next one | `cancelled_press_does_not_debounce_the_next_one` (also seen in `cancel_before_the_microphone_opens_stops_the_recording`) |
| 4. WAV replaced when hard links are refused | `concurrent_publishes_without_hard_links_never_overwrite` (two publishers released together by a barrier, 200 rounds) |
| 5. Failed copy not shown | `failed_delivery_is_reported_without_the_end_sound` |

The race tests of findings 1 to 3 use no sleep: the coordinator runs its real input path with a fake app, and the cancel or the press is placed exactly inside the race. The only pause point in the code, `during_cancel`, exists under `cfg(test)`.

`f31b42a` and `9a69e24` hold the tests with the old behaviour behind the same entry points; the commits that follow them are the fixes.

## In the app (Linux, debug `.deb` of the head)

Private Xvfb, D-Bus, PipeWire graph and empty home; no delay added in the app.

| Series | Result |
| --- | --- |
| Signal, then D-Bus cancel 0, 5, 10 ms later: microphone still on 2 s later | 0 of 10, 0 of 10, 0 of 10 |
| New press 0, 5, 10, 50 ms after the cancel of a recording: it records | 10 of 10 each |
| New press 0, 5, 10, 50 ms after the cancel of a start: it records | 10 of 10 each |
| Normal dictation | 3 of 3 pasted, one History row and one WAV each |

In the cancel series nothing was pasted, and History and `recordings/` did not change.

An earlier build of this work (`164da77`) still failed once in 10 at 0 ms (`runs/164da77-signal.txt`): the thread that reads the signals woke up 14 ms after the signal, once the cancel was over. The signal handler now notes the signal itself. That late wake-up did not happen again in the series on the head, so the unit test is the proof for it.

Not tested in the app: macOS, Windows, system audio mute (unit tests only).

## Files

- `red-tests.txt`, `green-tests.txt`, `full-cargo-test.txt` (294 passed)
- `runs/`: summary and one record per attempt
- `tools/`: the scripts. `run.sh` needs `REPO` (a checkout, for the `verify-dictus-desktop` helpers), `OUT`, and `CORPUS_REPO` (a repository of speech clips)
