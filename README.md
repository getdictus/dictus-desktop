# Proof for PR 147 (issue #146)

- `before-tests.txt`: the PR's tests on the filter of `main` f2e7994a. 14 passed, 18 failed. The tests drive `transcript_cleanup::clean`, extracted from `main` with no behaviour change (commit 2ff9220). The `custom_words` argument is left out, since that filter does not have it. After this run, `hesitations_keep_millimetres` became `hesitations_keep_units` and got the `3 hm` case.
- `after-tests.txt`: full `cargo test` on 637a204. 279 passed, 0 failed.

Run on macOS (Apple Silicon) with `cargo test --lib -- hesitations transcript_cleanup` before, `cargo test` after.
