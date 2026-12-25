# Proofs for the third review of #143, at `cdf2e8d`

Head: `9fd306b593be1646072a85a9554c6bb7b534f38a`. The four findings were true and are fixed.

| Finding | Test |
| --- | --- |
| 1. Quit right after a cancel leaves the system audio muted | `exit_waits_for_the_unmute_but_not_for_ever`, `exit_while_muted_unmutes_and_allows_no_new_mute` |
| 2. The mute of an ended dictation runs during the next one | `mute_of_an_ended_dictation_never_runs_in_the_next_one`; guard: `mute_running_when_its_dictation_ends_is_undone` |
| 3. The wait for the unmute delays the paste | `paste_does_not_wait_for_the_unmute`, `end_sound_is_dropped_when_a_new_dictation_starts_during_its_wait`, `nothing_pasted_neither_waits_nor_plays`; guard: `end_sound_plays_at_once_when_nothing_is_muted` |
| 4. Quit right after a paste loses the History entry | `exit_waits_for_a_committed_save` |

`7ac2a3c` holds the tests with the old behaviour behind the same entry points: `red-tests.txt`, 7 failed, the two guards pass. `green-tests.txt` is the same on the head. The tests use channels, no sleep; time limits only bound a wait.

## Quit, in the app, with the real system audio (Linux)

The app calls the system's own `wpctl`, on the machine's own PipeWire (output "Dummy Output", no speaker). The rest is private: display, D-Bus, home, and a second PipeWire for the microphone (`tools/wpctl-real` only points `wpctl` at the machine's PipeWire). Each attempt is a new app: dictation, wait until `wpctl` shows MUTED, cancel, then Quit of the tray menu 1 to 18 ms later.

| Output after the process has ended | `cdf2e8d` | head |
| --- | --- | --- |
| Cancel, then quit at once: still muted | 10 of 10 | 0 of 10 |
| Quit while recording, muted, no cancel: still muted | 3 of 3 | 0 of 3 |

The head took at most 119 ms to exit. The output was put back to its first state after every attempt.

## Other series on the head

| Series | Result |
| --- | --- |
| Normal dictation | 3 of 3 pasted, one History row and one WAV each |
| Signal, then D-Bus cancel at once: microphone still on 2 s later | 0 of 5 |
| Dictation with "Mute While Recording" | 3 of 3 pasted, output unmuted before the end sound |
| Same, the unmute stuck until the paste | 3 of 3: pasted while still muted, end sound 2 ms after the unmute |
| Cancel with "Mute While Recording" | 3 of 3: capture closed, output unmuted |
| Same, while the mute command hangs | 3 of 3: capture closed, output unmuted once it answered |

The last four use a private null sink and `tools/wpctl`, a stand-in that can hang. In the mute series, the sixth dictation shows no new History row in the count: the limit is 5 entries by default, so the oldest one went (the log has six saves).

Two mute runs were thrown away: the test helpers that link the app's streams had died, so a run had no feedback sound (`runs/head-mute-no-output.txt`) and another never got its microphone. `run.sh` restarts them.

The package of these series was built at `2ba4db2`; `9fd306b` only adds an attribute that silences a warning.

Not tested in the app: macOS, Windows, the updater, a History save cut by a quit (unit test only).

## Files

- `red-tests.txt`, `green-tests.txt`, `full-cargo-test.txt` (310 passed)
- `runs/`: one line per attempt; `base-` is `cdf2e8d`, `head-` the head
- `tools/`: the scripts; see the first lines of `run.sh` and `quit.sh`
