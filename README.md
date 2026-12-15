# Proof for PR #127: spoken punctuation

Current head: `d8f8838c70acd23c8767c50b0997de5b48749b00`. It adds the unaccented « A la ligne » at the start of a sentence. French was run again on this head. English was run on `df1b594`. The commit between the two, `d8f8838`, adds French cues only, and the English rows of the test table did not change.

Machine: Linux, tier 1 of `verify-dictus-desktop`. The debug .deb ("Dictus Dev", `com.dictus.desktop.dev`) runs on a private Xvfb `:120`, with its own D-Bus and an empty HOME. Pierre's data was not touched: the fingerprint was the same before and after each run, and Cleanup reported OK.

The proof on Pierre's M1 (tier 3) is still to do, because its disk is full.

## Method (path a, the real app)

1. `tools/tts_espeak.py` synthesizes each sentence with the installed `libespeak-ng` (voices `fr` and `en`, called through ctypes, nothing installed). Then `ffmpeg -ar 16000 -ac 1` makes a 16 kHz mono WAV (`audio/`).
2. `launch.sh --model turbo` seeds Whisper Turbo (`ggml-large-v3-turbo.bin`) from the shared cache. The language is set in General → Language. The WAV goes in through Transcribe File → file picker. That is `TranscriptionManager::transcribe`, the function that applies `spoken_punctuation::apply`.
3. Raw Whisper output: whisper.cpp writes its beam-search trace to the app's stderr. `tools/whisper_raw.py` rebuilds the best decoder's text from that trace. The converted text is the screen and `transcription_text` in the run's `history.db`.

Spoken sentences:

- FR: `Bonjour virgule je teste la dictée point à la ligne c'est un point de vue intéressant point est-ce que ça marche point d'interrogation`
- EN: `Hello comma this is a test period new line we need a period of time to decide question mark`

## Results on `d8f8838` (French)

Files: `screens/06`, `07`, `08`, `whisper-raw-d8f8838-fr.txt`, `history-db-d8f8838-fr.txt`, `app-log-lines-d8f8838-fr.txt`.

| Language | Raw Whisper output | Converted output (screen and History) |
|---|---|---|
| fr | `Bonjour, je teste la dictée. A la ligne c'est un point de vue intéressant. Est-ce que ça marche ?` | `Bonjour, je teste la dictée.`⏎`C'est un point de vue intéressant. Est-ce que ça marche ?` |
| auto | `Bonjour virgule je teste la dictée. A la ligne c'est un point de vue intéressant. Est-ce que ça marche ?` | `Bonjour, je teste la dictée.`⏎`C'est un point de vue intéressant. Est-ce que ça marche ?` |

Both are exactly the expected text. Whisper Turbo already writes `.` and `?` itself, and it keeps the `.` before « A la ligne », so that period stays and no second one is added. In auto, Whisper left « virgule » as a word this time, and the layer turned it into `,`.

## Results on `df1b594` (English, plus the first French run)

Files: `screens/01` to `05`, `whisper-raw.txt`, `history-db.txt`, `app-log-lines.txt`.

| Run | Language | Raw Whisper output | Converted output |
|---|---|---|---|
| 1 | fr | `Bonjour, je teste la dictée. A la ligne c'est un point de vue intéressant. Est-ce que ça marche ?` | identical: no line break, which led to the fix in `d8f8838` |
| 2 | en | `Hello comma, this is a test period new line, we need a period of time to decide question mark.` | `Hello, this is a test.`⏎`We need a period of time to decide?` |
| 3 | auto (FR file) | `Bonjour, je teste la dictée. A la ligne, c'est un point de vue intéressant. Est-ce que ça marche ?` | identical (same reason) |
| 4 | auto (EN file) | `Hello, comma, this is a test period new line. We need a period of time to decide, question mark.` | `Hello, this is a test.`⏎`We need a period of time to decide?` |

English is exactly the expected text, in `en` and in auto.

Timings: Turbo on 4 CPU threads takes about 40 s per file in a fixed language and 80 s in auto.
