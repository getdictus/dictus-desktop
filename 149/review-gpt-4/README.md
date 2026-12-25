# Proofs for the fourth review of #143, at `9fd306b`

Head: `680a33d73c0a5af408ab4080367a33e7f6c19bb3`. The four findings were true. Three are fixed; of the fourth, the missing session check is fixed and the lock is declined, see the review thread.

| Finding | Test |
| --- | --- |
| 1. A dictation can commit while the app exits | `dictation_is_discarded_while_the_app_exits`; `exit_waits_for_a_committed_save` already covered the admitted one |
| 2. No mute any more after an update that did not install | `aborted_exit_mutes_again_a_dictation_still_recording`, `exit_while_muted_unmutes_and_allows_no_new_mute` (adapted); guard: `aborted_exit_mutes_nothing_once_the_dictation_ended` |
| 3. A mute not started yet can run after the cancel | `mute_not_started_yet_is_withdrawn_by_the_cancel`; guard: `mute_already_started_is_undone_only_once_the_capture_stopped` |
| 4. The immediate end sound does not check the session | `end_sound_is_dropped_when_a_new_dictation_started_during_the_paste` |

`ad4e474` holds the tests with the old behaviour behind the same entry points: `red-tests.txt`, 5 failed. `green-tests.txt` is the same selection on the head, 29 passed; `full-cargo-test.txt`: 316 passed. Channels, no sleep.

## In the app (Linux)

Same setup as `../review-gpt-3`: private display, D-Bus and home, the system's own `wpctl` on the machine's real PipeWire ("Dummy Output"), a new app per attempt, and the output put back to its first state (`Volume: 1.00` before and after each series).

**Quit while the dictation is processed** (`work`): tray Quit 60, 120, 180, 240, 300, 360, 400, 440, 480 and 540 ms after the stop.

| Left by the quit | `9fd306b` | head |
| --- | --- | --- |
| WAV without its History row | 3 | 0 |
| Temporary WAV: the process ended before the transcription did | 3 | 2 |
| Row and WAV, not pasted yet | 2 | 1 |
| Everything, or nothing at all | 2 | 7 |

The second and third lines are issue #161: `main` has them too, by reading its code. The machine was busier during the `9fd306b` series (transcription done after about 450 ms instead of 410), so the same delay does not fall at exactly the same moment.

**The same with a slow unmute** (`slow`): `tools/wpctl-slow` waits 380 to 480 ms, and once 1200 ms, before it calls the real `wpctl`. Quit 100 ms after the stop, so the exit has found no save and is waiting for the unmute when the dictation wants to commit.

| | `9fd306b` | head |
| --- | --- | --- |
| Dictation saved after the exit began, never pasted | 9 of 10 | 0 of 10 |
| Nothing left at all | 0 of 10 | 9 of 10 |
| Temporary WAV (#161) | 1 of 10 | 1 of 10 |

In this series `9fd306b` always wrote the row: the WAV without a row was seen in the first series only.

**Other series on the head**

| Series | Result |
| --- | --- |
| Cancel, then quit at once: output still muted | 0 of 10 |
| Quit while recording, muted: output still muted | 0 of 3 |
| Normal dictation | 3 of 3 pasted, one row and one WAV each |
| Signal, then D-Bus cancel at once: microphone still on 2 s later | 0 of 5 |

Not tested in the app: macOS, Windows, the updater (including an update that fails to install), the pill going back to idle after a refusal.

## Files

- `runs/`: one line per attempt; `base-` is `9fd306b`, `head-` the head. In `quit*` and `work`/`slow`, `OK` means everything or nothing
- `tools/`: the scripts; see the first lines of `quitwork.sh`, `quit.sh` and `run.sh`
