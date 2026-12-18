# Transcription models

The Models page lists the downloaded models (the active one marked « Active ») and those available to download, with accuracy and speed bars, size, languages (« English Only », « Multi-language », « Translate to English »), a language filter, and Delete. Clicking a downloaded model makes it active; clicking an available one downloads it. The footer shows the active model and lets the user switch.

- **ID:** `models.transcription`
- **Desktop status:** present
- **Tiers:** 1 (catalogue, download of Moonshine V2 Tiny, select, delete; load time, WER and latency per model with `helpers/bench.sh`, see `../SKILL.md` → Dictation benchmark), 4 (quality, speed on real voice)
- **Screens:** `app.settings.models`, `app.settings.general` (footer) — see [screens.md](screens.md)

## Sub-features

- `models.catalogue`: « Downloaded Models » and « Available to Download ». — present
- `models.recommended`: « Recommended » badge (onboarding only). — present
- `models.download`: progress, verifying, extracting. — present
- `models.select`: click a downloaded card, or the footer menu. — present
- `models.delete`: « Delete » on a downloaded card. — present
- `models.languages`: « All Languages » filter. — present
- `models.preparation`: the model loads on selection (`Successfully loaded transcription model`). — present
- `models.long-audio` _(desktop-only)_: a recording longer than the engine's window (Parakeet V3 6 s; Moonshine Base, streaming Moonshine and Canary 20 s) is transcribed in windows cut at pauses and joined (`audio_toolkit/long_audio.rs`, #82, #85). Proof: `Transcribing Ns of audio in N windows` in the app's log, and the long clips' WER in `bench.sh`. Shorter recordings and other engines (Whisper, SenseVoice, GigaAM, Cohere) take one call. — present
- `models.cohere-nano-trial` _(desktop-only, trial, #43)_: Cohere Transcribe 2 Nano (Q8_0 GGUF, 503 MB, 14 languages, engine `transcribe-cpp`) is listed only while Settings → Debug → « Cohere Nano trial » is on (off by default). Off: absent from the catalogue, the footer and onboarding, even with its file on disk. The switch first waits (up to 30 s) for the model loading slot and holds it until the end; if the slot stays busy nothing changes and a « still loading, try again » toast shows. Turning it off unloads a resident Nano whatever model is selected (log `Nano unloaded from memory`); if Nano was selected, or nothing is selected while that previous model is still recorded (an earlier failed restore), it returns to the model used before Nano (`model_before_cohere_nano`, kept until the replacement is selected; selecting Nano again from an empty selection keeps it, selecting any other model clears it), else the first downloaded model by name; log `Cohere Nano trial off, back to model …`. If no model can be selected the command fails (log `no model could be selected`), the switch shows off and a « select or download another model » toast shows. A Nano transcription that ends after that drops Nano instead of putting it back, unless the trial is on and Nano is selected again by then (turning the trial off then on during the run is not enough). A Nano download switched off during its SHA-256 check is not installed (log `stopped after verification: model no longer listed`). Nano is stored in its own folder, `models/cohere-nano/`, where the custom post-processing GGUF import cannot write; a Nano file left at the top of `models/` by an earlier build moves there at startup only if its SHA-256 matches (log `Moved Cohere Nano into its own folder`), and that old top-level name stays refused by the import and unlisted as a custom LLM (case ignored). A Nano run that hits its output limit is a failed transcription: the recording stays in History without text. Nano splits audio past 35 s itself (`cohere_v2: long form: … piece(s)` in the log). Tier 1 proof 2026-12-17: `journey-dictation.sh` all-fr/all-en and `journey-long-dictation.sh` (3 min 11 s) with Nano, then the switch off and Parakeet back. — trial
- `models.custom` _(desktop-only)_: models not in the catalogue show « Not officially supported ». — present

## How to get to it (user POV)

1. Sidebar → « Models ».
2. Footer → the model name → pick another.

## Driving it with x.py

Not yet run end to end (2026-11-17): coordinates come from the tier-1 captures in `../screens/`; the first run that drives this recipe confirms or fixes them.

Preconditions: `READY`, `journey-onboarding.sh` → `PASS` (Moonshine V2 Tiny active).

- **Open.** `helpers/nav.sh models`; `helpers/evidence.sh 30-models`: « Moonshine V2 Tiny » with « Active » under « Downloaded Models ».
- **Filter.** Click « All Languages » (`helpers/x.py click 574 114`) and capture the menu; close with `helpers/x.py key Escape`.
- **Delete.** Not on the active model. To prove delete, download a second small model first (Moonshine Base, 55 MB) only when the change is about models.
- **Proof.** Capture plus `<name>.state.txt` listing `models/` in the isolated dir.

## Gotchas

- Every download is real and comes from `blob.handy.computer`. Stay with Moonshine V2 Tiny unless the change needs another model.
- Whisper models use whisper.cpp with Vulkan on Linux. On this machine the user `pierre` cannot open `/dev/dri/renderD128` (group `render`), so the app logs `ggml_vulkan: No devices found.` and Whisper runs on the CPU (measured 2026-11-18 by `bench.sh`). A Whisper timing from tier 1 is a CPU timing.
- A model file copied into `models/` while the app runs is not seen until a download, a cancel or a delete refreshes the list (`update_download_status`), or the next start. Download through the UI instead, or seed it with `launch.sh --model`.
- For Nano, seed nothing: launch with `--model parakeet-tdt-0.6b-v3`, turn the trial on in Debug (Ctrl+Shift+D, sidebar « Debug », toggle at 614,234 unscrolled), click its card on the Models page to download it (it becomes active), then append `MODEL=cohere-transcribe-2-nano` to the run's `run.env` so the journeys expect it.
- The isolated data dir keeps 5 history entries by default: a series longer than that loses its first rows. Raise Advanced → History Limit (input at 535,270 after scrolling down) before a series whose rows you will read again.
- With several models on disk and none selected, the app auto-selects the first downloaded one of a `HashMap`: not deterministic. Seed one model per launch to choose it (`launch.sh --model`).
