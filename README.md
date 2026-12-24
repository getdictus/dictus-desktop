# Proof for PR 147 (issue #146)

- `before-tests.txt`: new tests on commit 2ff9220, which has the filter of `main` f2e7994a. 12 passed, 14 failed.
- `after-tests.txt`: full `cargo test` on commit 314f878, with the fix. 277 passed, 0 failed.

Run on macOS (Apple Silicon) with `cargo test --lib -- hesitations transcript_cleanup` before, `cargo test` after.
