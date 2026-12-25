# Proofs for the second review of #143, at `fbad717`

Head: `cdf2e8dd77a1a80dd63ab5e25bdb4c6c3274a750`. The review opened six threads. Four findings and one part of a fifth were fixed here; the rest is already on `main` (`f2e7994a`) and has its own issue.

| Finding | Outcome | Test |
| --- | --- | --- |
| 1. A push-to-talk release from before a cancel ends a newer recording | fixed | `release_from_before_a_cancel_does_not_stop_the_next_recording` |
| 2. An older signal handler overwrites a newer one | fixed | `older_signal_handler_finishing_last_keeps_the_newer_press` |
| 3. No History row, but the WAV stays | fixed | `wav_is_removed_when_its_history_row_was_not_inserted`; guard: `wav_is_kept_when_only_the_cleanup_after_its_row_failed` |
| 4. A cancel unmutes before the capture has stopped | fixed | `cancel_stops_the_capture_before_unmuting` |
| 5. A mute command that hangs keeps a cancel from closing the microphone | fixed (regression of #143) | `cancel_stops_the_capture_while_the_mute_of_the_start_is_stuck`, `cancel_stops_the_capture_while_the_mute_after_the_start_sound_is_stuck`; guard: `end_sound_waits_for_the_unmute_unless_it_is_stuck` |
| 5. The mute commands have no time limit | already on `main` | [#158](https://github.com/getdictus/dictus-desktop/issues/158) |
| 6. macOS, Windows: an old unregister removes the new Escape shortcut | already on `main` | [#159](https://github.com/getdictus/dictus-desktop/issues/159) |
| 7. A cancel during the extra recording buffer leaves the microphone open | already on `main`, 0 ms by default | [#160](https://github.com/getdictus/dictus-desktop/issues/160) |

`f897deb` holds the tests with the old behaviour behind the same entry points: `red-tests.txt`, 6 failed. The two guards pass there or came with the fix. `green-tests.txt` is the same selection on the head. The tests use channels, no sleep; a time limit only bounds a failure.

## In the app (Linux, debug `.deb` of the head)

Private Xvfb, D-Bus, PipeWire graph and empty home; no delay added in the app.

| Series | Result |
| --- | --- |
| Signal, then D-Bus cancel 0, 5, 10 ms later: microphone still on 2 s later | 0 of 10, 0 of 10, 0 of 10 |
| New press 0, 5, 10, 50 ms after the cancel of a recording: it records | 10 of 10 each |
| New press 0, 5, 10, 50 ms after the cancel of a start: it records | 10 of 10 each |
| Normal dictation | 3 of 3 pasted, one History row and one WAV each |
| Dictation with "Mute While Recording" | 3 of 3 pasted; muted after the start sound, unmuted 15 to 20 ms after the stop, before the end sound |
| Cancel with "Mute While Recording" | 3 of 3: capture stream closed, output unmuted |
| Same, while the mute command hangs | 3 of 3: capture stream closed within 151 ms while the command still hung; output unmuted once it answered |

In the mute series the app plays into a private null sink. That graph has no session manager, so there is no default output for the real `wpctl`: `tools/wpctl` stands in for it, mutes the null sink, logs each command, and hangs on demand. In the cancel rows the unmute can come before the capture stream has gone from the graph: the recorder stops first, then the output is unmuted, then the device closes.

A first run of the mute series was thrown away: the test script had not linked the app's capture stream to the virtual microphone. `run.sh` now restarts that helper.

Not tested in the app: macOS, Windows, the real mute commands.

## Files

- `red-tests.txt`, `green-tests.txt`, `full-cargo-test.txt` (302 passed)
- `runs/`: summary and one record per attempt
- `tools/`: the scripts. `run.sh` needs `REPO` (a checkout, for the `verify-dictus-desktop` helpers), `OUT`, `CORPUS_REPO` (a repository of speech clips) and, for `mute`, `SHIM` (a folder with `wpctl`)
