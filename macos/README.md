# macOS proof for PR #127: spoken punctuation

Head: `d8f8838c70acd23c8767c50b0997de5b48749b00` (`feat/26-spoken-punctuation`). Machine: Pierre's Mac, Apple M1 Pro, macOS 27.2.1, whisper.cpp on Metal. Model: Whisper Turbo (`ggml-large-v3-turbo.bin`, SHA-256 `1fc70f77…bc69`, the same as the app catalogue).

## This is the fallback, not the app

The plan was to import each WAV in the dev app ("Dictus Dev", `com.dictus.desktop.dev`) and capture its window. That could not be done. The Mac's console belongs to another user's session (fast user switching). Pierre's session runs in the background with no screen. `bun run tauri dev` built and started the app, but its main window never reached the screen, and the WebKit page never ran its script. That held in no-focus mode and with `DICTUS_DEV_NO_FOCUS=0`. Nothing was forced: no session switch, nothing done in the other session.

The fallback, agreed beforehand, is a Rust example outside the PR, `tools/proof_127.rs`. It follows the steps `TranscriptionManager::transcribe` takes for a Whisper model, with the app's default settings (no custom words, no custom filler words, no translation). It calls the crate's own code:

1. `audio_toolkit::decode_to_mono_16k`, the file-import decoder
2. `WhisperEngine::load`, then `transcribe_with` with `WhisperInferenceParams { language, translate: false, initial_prompt: None, .. }`, where `auto` gives `language: None`
3. `audio_toolkit::filter_transcription_output(text, "fr-FR", &None)`. `fr-FR` is the `app_language` the dev app gave itself on this Mac.
4. `spoken_punctuation::apply(text, language, false)`, with the PR's `src/spoken_punctuation.rs` included as is through `#[path]`

It does not go through the UI, the History, the paste step or `run_job`. The Linux proof (tier 1, `../README.md`) covers those. `tools/harness.vite.config.ts` is the in-page driver tried for the app. It is kept here only to document the attempt.

The screenshots in `screens/` render the terminal output. There was no screen to capture a terminal window from. `terminal-output.txt` holds the same text.

## Method

- Audio (`audio/`): `say -v Thomas` (FR) and `say -v Samantha` (EN), then `afconvert -f WAVE -d LEI16@16000 -c 1` (16 kHz mono).
  - FR: `Bonjour virgule je teste la dictée point à la ligne c'est un point de vue intéressant point est-ce que ça marche point d'interrogation`
  - EN: `Hello comma this is a test period new line we need a period of time to decide question mark`
- Command, from `src-tauri/` with `tools/proof_127.rs` copied to `examples/`:

  ```
  cargo run --example proof_127 -- "$MODELS/ggml-large-v3-turbo.bin" fr-FR \
    fr:audio/fr-spoken-punctuation.wav en:audio/en-spoken-punctuation.wav \
    auto:audio/fr-spoken-punctuation.wav auto:audio/en-spoken-punctuation.wav
  ```

- A second run gave identical output.
- Translation was not turned on. `rules_for` gives `en` the English table without it.

## Results

| # | File | Language | Raw Whisper | Converted (⏎ = line break) | Expected? |
|---|---|---|---|---|---|
| 01 | FR | fr | `Bonjour, je teste la dictée. A la ligne c'est un point de vue intéressant. Est-ce que ça marche ?` | `Bonjour, je teste la dictée.`⏎`C'est un point de vue intéressant. Est-ce que ça marche ?` | yes, exact |
| 02 | EN | en | `hello comma this is a test period new line we need a period of time to decide question mark` | `hello, this is a test.`⏎`We need a period of time to decide?` | lowercase `hello` |
| 03 | FR | auto | `Bonjour, je teste la dictée.A la ligne c'est un point de vue intéressant.Est-ce que ça marche ?` | `Bonjour, je teste la dictée.`⏎`C'est un point de vue intéressant.Est-ce que ça marche ?` | no space in `intéressant.Est-ce` |
| 04 | EN | auto | `Hello comma this is a test period new line we need a period of time to decide question mark.` | `Hello, this is a test.`⏎`We need a period of time to decide?` | yes, exact |

Both differences come from Whisper's raw text. The layer converted every cue.

- 02: in `en`, Whisper wrote no punctuation and started with a lowercase `hello`. All five cues were converted. The `w` after the line break was capitalized, but the first letter of the text was not. On Linux, Whisper gave `Hello`.
- 03: in auto, Whisper wrote `dictée.A` and `intéressant.Est-ce` without spaces. « A la ligne » after `dictée.` still became a line break. The missing space after `intéressant.` came from Whisper and was left as it was.
- In 04, Whisper's final `.` after « question mark » was replaced: the result has `?` and no `.`.
