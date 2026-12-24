# Proof for PR 147 (issue #146)

- `before-main-tests.txt`: the PR's final tests on the filter of `main` f2e7994a. 15 passed, 21 failed. The tests drive `transcript_cleanup::clean`, extracted from `main` with no behaviour change (commit 2ff9220). The `custom_words` argument is left out, since that filter does not have it.
- `before-637a204-tests.txt`: the tests for `auto` with the app in another language and for the names in capitals, before their fix. 64 passed, 3 failed.
- `after-tests.txt`: full `cargo test` on 67b436b. 283 passed, 0 failed.

Run on macOS (Apple Silicon).
