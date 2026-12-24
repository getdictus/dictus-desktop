# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Development Commands

**Prerequisites:** [Rust](https://rustup.rs/) (latest stable), [Bun](https://bun.sh/)

```bash
# Install dependencies
bun install

# Run in development mode (runs as "Dictus Dev", com.dictus.desktop.dev —
# its own data folder, next to an installed Dictus; see BUILD.md "Dev identity")
bun run tauri dev
# If cmake error on macOS:
CMAKE_POLICY_VERSION_MINIMUM=3.5 bun run tauri dev

# Build for production
bun run tauri build

# Linting and formatting (run before committing)
bun run lint              # ESLint for frontend
bun run lint:fix          # ESLint with auto-fix
bun run format            # Prettier + cargo fmt
bun run format:check      # Check formatting without changes
```

**Model Setup (Required for Development):**

```bash
mkdir -p src-tauri/resources/models
curl -o src-tauri/resources/models/silero_vad_v4.onnx https://blob.handy.computer/silero_vad_v4.onnx
# Note: This URL is from the upstream Handy CDN. A Dictus-owned CDN migration is planned (V2 INFR-01).
```

## Architecture Overview

Dictus Desktop is a cross-platform desktop speech-to-text app built with Tauri 2.x (Rust backend + React/TypeScript frontend).

### Backend Structure (src-tauri/src/)

- `lib.rs` - Main entry point, Tauri setup, manager initialization
- `managers/` - Core business logic:
  - `audio.rs` - Audio recording and device management
  - `model.rs` - Model downloading and management
  - `transcription.rs` - Speech-to-text processing pipeline
  - `history.rs` - Transcription history storage
- `audio_toolkit/` - Low-level audio processing:
  - `audio/` - Device enumeration, recording, resampling
  - `vad/` - Voice Activity Detection (Silero VAD)
- `commands/` - Tauri command handlers for frontend communication
- `shortcut.rs` - Global keyboard shortcut handling
- `settings.rs` - Application settings management

### Frontend Structure (src/)

- `App.tsx` - Main component with onboarding flow
- `components/settings/` - Settings UI (35+ files)
- `components/model-selector/` - Model management interface
- `components/onboarding/` - First-run experience
- `hooks/useSettings.ts`, `useModels.ts` - State management hooks
- `stores/settingsStore.ts` - Zustand store for settings
- `bindings.ts` - Auto-generated Tauri type bindings (via tauri-specta)
- `overlay/` - Recording overlay window code

### Key Patterns

**Manager Pattern:** Core functionality organized into managers (Audio, Model, Transcription) initialized at startup and managed via Tauri state.

**Command-Event Architecture:** Frontend → Backend via Tauri commands; Backend → Frontend via events.

**Pipeline Processing:** Audio → VAD → Whisper/Parakeet → Text output → Clipboard/Paste

**State Flow:** Zustand → Tauri Command → Rust State → Persistence (tauri-plugin-store)

## Internationalization (i18n)

All user-facing strings must use i18next translations. ESLint enforces this (no hardcoded strings in JSX).

**Adding new text:**

1. Add key to `src/i18n/locales/en/translation.json`
2. Use in component: `const { t } = useTranslation(); t('key.path')`

**File structure:**

```
src/i18n/
├── index.ts           # i18n setup
├── languages.ts       # Language metadata
└── locales/
    ├── en/translation.json  # English (source)
    ├── es/translation.json  # Spanish
    ├── fr/translation.json  # French
    └── vi/translation.json  # Vietnamese
```

## Code Style

**Rust:**

- Run `cargo fmt` and `cargo clippy` before committing
- Handle errors explicitly (avoid unwrap in production)
- Use descriptive names, add doc comments for public APIs

**TypeScript/React:**

- Strict TypeScript, avoid `any` types
- Functional components with hooks
- Tailwind CSS for styling
- Path aliases: `@/` → `./src/`

## Commit Guidelines

Use conventional commits:

- `feat:` new features
- `fix:` bug fixes
- `docs:` documentation
- `refactor:` code refactoring
- `chore:` maintenance

## Releases and git tags

**Run this once per clone, before anything else:**

```bash
git config remote.upstream.tagOpt --no-tags
```

This clone has two remotes: `origin` (`getdictus/dictus-desktop`) and `upstream` (`cjpais/Handy`), the project Dictus forked from. Git stores tags in a single global namespace, not per remote, so a plain `git fetch upstream` drops all of Handy's release tags into the same bucket as ours. Where a name already exists git keeps the existing one, so whichever was fetched first wins.

The version numbering overlaps: Handy shipped its own `v0.1.x` and `v0.2.x`. Without the config above, `v0.2.1` in a fresh clone resolves to Handy's July 2025 commit rather than the Dictus release — and `git log v0.2.1..HEAD` reports ~715 commits instead of ~36.

**Consequences for release work:**

- `origin` is the only source of truth for release tags. Check it before trusting a local tag:
  ```bash
  git ls-remote --tags origin
  ```
- Never build a changelog or a release delta from a local tag that has not been checked against that list.
- A local tag that is not in that list came from Handy and is not ours.

**Repairing a polluted clone** — deletes local tags only, touches no remote:

```bash
git tag -l | xargs git tag -d
git config remote.upstream.tagOpt --no-tags
git fetch origin --tags
```

**Fetching a Handy tag on purpose**, namespaced so it cannot shadow ours:

```bash
git fetch upstream refs/tags/v0.8.3:refs/tags/handy/v0.8.3
```

## CLI Parameters

Dictus Desktop supports command-line parameters on all platforms for integration with scripts, window managers, and autostart configurations.

**Implementation files:**

- `src-tauri/src/cli.rs` - CLI argument definitions (clap derive)
- `src-tauri/src/main.rs` - Argument parsing before Tauri launch
- `src-tauri/src/lib.rs` - Applying CLI overrides (setup closure + single-instance callback)
- `src-tauri/src/signal_handle.rs` - `send_transcription_input()` reusable function

**Available flags:**

| Flag                     | Description                                                                        |
| ------------------------ | ---------------------------------------------------------------------------------- |
| `--toggle-transcription` | Toggle recording on/off on a running instance (via `tauri_plugin_single_instance`) |
| `--toggle-post-process`  | Toggle recording through the active Smart Mode on/off on a running instance        |
| `--cancel`               | Cancel the current operation on a running instance                                 |
| `--start-hidden`         | Launch without showing the main window (tray icon still visible)                   |
| `--no-tray`              | Launch without the system tray icon (closing window quits the app)                 |
| `--debug`                | Enable debug mode with verbose (Trace) logging                                     |

**Key design decisions:**

- CLI flags are runtime-only overrides — they do NOT modify persisted settings
- Remote control flags (`--toggle-transcription`, `--toggle-post-process`, `--cancel`) work by launching a second instance that sends its args to the running instance via `tauri_plugin_single_instance`, then exits
- `send_transcription_input()` in `signal_handle.rs` is shared between signal handlers and CLI to avoid code duplication; it re-routes the legacy `transcribe_with_post_process` id to the active Smart Mode (`smart_mode_{active_id}`) so CLI/signal post-process triggers run the live Smart Mode pipeline rather than the retired pre-v1.3 prompt snapshot
- `CliArgs` is stored in Tauri managed state (`.manage()`) so it's accessible in `on_window_event` and other handlers

## Debug Mode

Access debug features: `Cmd+Shift+D` (macOS) or `Ctrl+Shift+D` (Windows/Linux)

## Platform Notes

- **macOS**: Metal acceleration, accessibility permissions required
- **Windows**: Vulkan acceleration, code signing
- **Linux**: OpenBLAS + Vulkan, limited Wayland support, overlay disabled by default

## Agent skills

### Issue tracker

Issues live as GitHub issues on `getdictus/dictus-desktop` (the `origin` remote), managed with the `gh` CLI. Never file issues against the `upstream` Handy remote. See `docs/agents/issue-tracker.md`.

### Triage labels

The five canonical triage roles, each using its default label string: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: `CONTEXT.md` and `docs/adr/` at the repo root, both created lazily by `/domain-modeling`. See `docs/agents/domain.md`.

### Verification and test tiers

Use the `verify-dictus-desktop` skill (`.claude/skills/verify-dictus-desktop/`) for any change with a user-visible effect, before opening the PR. It builds the debug `.deb`, holding the shared lock `/tmp/dictus-gradle.lock` around each compile command only, then runs it under its own run lock `/tmp/dictus-desktop-run.lock` on a private Xvfb with a private D-Bus and an empty HOME, drives it, captures evidence outside the repository and cleans up, checking that Pierre's real data is untouched.

A PR that adds or changes a user-facing feature or screen MUST update the skill's `features/` and `features/screens.md` in the same PR, with the same IDs as the iOS and Android maps (`getdictus/dictus-ios`, `getdictus/dictus-android`, `.claude/skills/verify-dictus-*/features/`). The PR body names the tier used and what was left to the next tier.

Four test tiers, detailed in the skill's `SKILL.md` → Test tiers:

1. Linux on Xvfb: the default for every PR. Build, package, launch from an empty data dir, UI, onboarding, model download, settings. No audio device.
2. Windows VM `dictus-win` on the same Linux host: the CI installer of `pr-test-build.yml`, installed and launched as user `dictus`, then reverted to its clean snapshot. Short runs only (expired evaluation ISO).
3. macOS on Pierre's Mac, from a T3 thread on the Mac, for macOS-specific behaviour only, never stealing focus.
4. Pierre: real voice, transcription quality, feel. Batch test; nothing is merged before his OK.

**Heavy commands:** on the shared Linux machine, run every compile (`cargo build`/`test`/`clippy`, `bun run tauri build`) as `scripts/heavy.sh <command>`, and nothing else through it: no app, VM, dev server or wait.
It takes `/tmp/dictus-gradle.lock`, waits until enough RAM is available (`HEAVY_MIN_FREE_MB`, 4096), runs the command and returns its exit code.
Exit code 75: the wait ran out (`HEAVY_WAIT_SECS`, 1800) and the command was not started. Try again later; never delete the lock file or stop its holder.
Inside `flock /tmp/dictus-gradle.lock …` or another `heavy.sh` it does not wait for itself. On macOS and Windows it only warns and runs the command.

The machine is shared: hold `/tmp/dictus-gradle.lock` only while a compile runs (never while the app or the VM runs), never leave anything running, and never put destructive commands (`rm`, `kill`, `virsh destroy`) inside `bash -c` strings or loops; use the skill's helpers.

**Release gate:** `release.yml` only creates a draft. Nothing is published before the tiers run on the draft's own artifacts and Pierre gives a written OK; see `docs/RUNBOOK-updater-signing.md` §6.

### pstack

pstack (<https://github.com/cursor/plugins/tree/main/pstack>) is the reference toolbox for agent workflows. It provides `create-verification-skill` and `maintain-verification-skill` (both user-invoked only), `unslop` for prose, `tdd`, `poteto-mode` and a set of engineering principle skills. It is enabled for this repo through `.claude/settings.json`; Claude Code asks you to trust the `cursor-plugins` marketplace on first use.
