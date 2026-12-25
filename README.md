# Proofs for #137: cancel during embedded inference, single commit point, and mute ordering

Stacked on #112 (`fix/8-silent-mic-diagnostic` at `0179b7e88d5158bf3c3f123e36b38ee00196e548`).

- Branch: `fix/137-cancel-commit-order`
- Head commit: `941137ba96eb41b3a23158bf336919319a9daf8e` (initial fix `19fe7fd76f115093881e449afb86ff2b1bd17a03` + #143 review follow-ups `941137ba96eb41b3a23158bf336919319a9daf8e`)
- Environment: macOS Apple Silicon (M1), Rust `cargo test`, `cargo fmt --check`, `cargo clippy --lib --tests`

No frontend or UI gesture changes were made (cancellation during processing was already introduced in #102); all changes are backend concurrency, commit-ordering, mute-coordination, staging, and paste-outcome fixes.

## Files

- [`before-tests.txt`](./before-tests.txt): initial 16 regression tests run against pre-#137 behavior (`6 passed; 10 failed`).
- [`after-tests.txt`](./after-tests.txt): all 23 regression tests after `941137ba` (`23 passed; 0 failed`), covering every #137 item and all 5 findings from the #143 review.
- [`full-cargo-test.txt`](./full-cargo-test.txt): full `cargo test` run on `941137ba` (`282 passed; 0 failed`).

## Coverage of #137 items & #143 review findings

| Item | Status | Regression test(s) |
| --- | --- | --- |
| Comment #1: Keep pipeline busy until embedded inference finishes (`actions.rs`, `llm.rs::run_inference`) | Fixed | `cancel_during_blocking_work_waits_for_worker_before_releasing_guard`, `cancel_before_blocking_work_never_spawns_it` |
| Comment #2 & Box 7: Single cancel/commit point before History/WAV persistence and paste | Fixed | `commit_point_is_mutually_exclusive_with_cancel`, `cancel_before_commit_point_discards_wav_and_skips_history_and_paste`, `commit_before_cancel_persists_history_and_pastes_even_if_cancel_arrives_later` |
| Box 1: Mute applied only once both stream is open and start sound ends | Fixed | `mute_applies_only_after_both_stream_and_sound_regardless_of_order` |
| Box 2: Install microphone mask before queueing start cue | Fixed | `mask_is_installed_before_start_cue_is_enqueued`, `mask_is_not_installed_when_cue_preparation_fails` |
| Box 3 & Box 4: Worker mute scoped to active session and serialized with stop/cancel `remove_mute` | Fixed | `stop_or_cancel_during_start_sound_prevents_late_mute`, `late_sound_from_previous_session_cannot_mute_new_session` |
| Box 5: Call `cancel_start_feedback()` before recorder cancel | Fixed | Direct ordering in `src-tauri/src/utils.rs::cancel_current_operation` |
| Box 6: Order Processing overlay transition against cancel hide | Fixed | `processing_overlay_stays_hidden_when_cancelled_before_or_during_show` |
| Box 8: Report actual insertion (`PasteOutcome`) instead of `PasteMethod::None`, queue end cue accordingly | Fixed | `paste_method_none_reports_skipped`, `active_paste_methods_report_inserted`, `end_sound_queues_only_when_text_was_actually_inserted` |
| #143 review #1 (Blocking): Stage WAV in unique temp file with cleanup on drop; publish under unique final name only after commit | Fixed | `staged_wav_cleans_up_partial_file_after_failed_write_and_cancel`, `two_staged_wavs_with_same_timestamp_do_not_collide_or_overwrite` |
| #143 review #2 (Minor): Register mute session under recorder state lock after invalidating lazy-close, before opening stream | Fixed | `lazy_close_racing_with_start_cannot_clear_new_mute_session` |
| #143 review #3 (Minor): Clear mute session before publishing Idle or waiting on `stop_recorder` | Fixed | `cancel_clears_mute_before_idle_and_blocks_waking_cue_during_recorder_shutdown` |
| #143 review #4 (Minor): Record insertion outcome immediately; report follow-up auto-submit/clipboard errors separately | Fixed | `successful_insertion_followed_by_clipboard_copy_error_preserves_inserted_outcome`, `insertion_error_returns_err_and_skips_follow_up_actions`, `end_sound_queues_only_when_text_was_actually_inserted` |
| #143 review #5 (Minor): Recover pending payload on paste dispatch failure and apply same commit/discard decision | Fixed | `rejected_paste_dispatch_still_commits_history_or_discards_on_cancel` |

## #149

Cancel sent at the moment of the press, fixed in `824b06a`: see [`149/`](./149/README.md).

Review of `824b06a`: see [`149/review-gpt/`](./149/review-gpt/README.md).

Second review, of `fbad717`: see [`149/review-gpt-2/`](./149/review-gpt-2/README.md).

Third review, of `cdf2e8d`: see [`149/review-gpt-3/`](./149/review-gpt-3/README.md).

Fourth review, of `9fd306b`: see [`149/review-gpt-4/`](./149/review-gpt-4/README.md).
