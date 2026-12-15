# Proof for PR #127: spoken punctuation

Head tested: `df1b59430e3e6cacfd3be6f2f0584d04728d6f87`, which includes the CodeRabbit fixes.

Machine: Linux, tier 1 of `verify-dictus-desktop`. The debug .deb ("Dictus Dev", `com.dictus.desktop.dev`) runs on a private Xvfb `:120`, with its own D-Bus and an empty HOME. Pierre's data was not touched: the fingerprint was the same before and after, and Cleanup reported OK.

The proof on Pierre's M1 (tier 3) is still to do, because its disk is full.

## Method (path a, the real app)

1. `tools/tts_espeak.py` synthesizes each sentence with the installed `libespeak-ng` (voices `fr` and `en`, called through ctypes, nothing installed). Then `ffmpeg -ar 16000 -ac 1` makes a 16 kHz mono WAV (`audio/`).
2. `launch.sh --model turbo` seeds Whisper Turbo (`ggml-large-v3-turbo.bin`) from the shared cache. The language is set in General → Language. The WAV goes in through Transcribe File → file picker (`screens/01-fr-file-picker.png`). That is `TranscriptionManager::transcribe`, the function that applies `spoken_punctuation::apply`.
3. Raw Whisper output: whisper.cpp writes its beam-search trace to the app's stderr. `tools/whisper_raw.py` rebuilds the best decoder's text from that trace (`whisper-raw.txt`). The converted text is the screen and `transcription_text` in the run's `history.db` (`history-db.txt`).

Spoken sentences:

- FR: `Bonjour virgule je teste la dictée point à la ligne c'est un point de vue intéressant point est-ce que ça marche point d'interrogation`
- EN: `Hello comma this is a test period new line we need a period of time to decide question mark`

## Results

| Run | Language | Raw Whisper output | Converted output (screen and History) |
|---|---|---|---|
| 1 | fr | `Bonjour, je teste la dictée. A la ligne c'est un point de vue intéressant. Est-ce que ça marche ?` | `Bonjour, je teste la dictée. A la ligne c'est un point de vue intéressant. Est-ce que ça marche ?` |
| 2 | en | `Hello comma, this is a test period new line, we need a period of time to decide question mark.` | `Hello, this is a test.`⏎`We need a period of time to decide?` |
| 3 | auto (FR file) | `Bonjour, je teste la dictée. A la ligne, c'est un point de vue intéressant. Est-ce que ça marche ?` | the same as the raw output |
| 4 | auto (EN file) | `Hello, comma, this is a test period new line. We need a period of time to decide, question mark.` | `Hello, this is a test.`⏎`We need a period of time to decide?` |

English (runs 2 and 4): the converted output is exactly the expected text, in both `en` and auto.

French (runs 1 and 3): the expected text is not reached.

- Whisper Turbo already turns « virgule », « point » and « point d'interrogation » into marks. The layer has nothing left to convert there, and « un point de vue » stays as text.
- Whisper writes the cue « à la ligne » as `A la ligne` at the start of a sentence: capital letter, no accent. The cue table only has `à la ligne`, so no line break is inserted. This is a gap in the PR, found by this proof.

Screens: `screens/02` to `05`. Timings: `app-log-lines.txt` (Turbo on 4 CPU threads, about 40 s per file in a fixed language, 80 s in auto).
