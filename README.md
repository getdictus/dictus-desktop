# Proofs for PR #120 (issue #118)

macOS, MacBook M1 Pro, Dictus Dev debug build of `feat/118-onboarding-5-steps`, portable mode with a fresh data folder, system language French. Window captures (680x570).

## Flag on (`VITE_DICTUS_ONBOARDING_V2=1`)

| Step | Screenshot |
| --- | --- |
| 1. Welcome | ![](on-1-welcome.png) |
| 2. Language, prefilled from the system locale | ![](on-2-language.png) |
| 3. One recommended model, one button | ![](on-3-model.png) |
| 3. "Other models" expanded | ![](on-3b-other-models.png) |
| 4. Permissions while the model downloads (31 %) | ![](on-4-permissions.png) |
| 4. Model downloaded, extracted and loaded | ![](on-4b-permissions-model-ready.png) |
| 5. Guided try, waiting | ![](on-5-try.png) |
| 5. Guided try, text in the test area | ![](on-5b-try-result.png) |
| Done, shortcut shown again | ![](on-6-done.png) |

## Flag off (default): unchanged onboarding

| Screen | Screenshot |
| --- | --- |
| Legacy permission screen | ![](off-1-legacy-permissions.png) |
| Legacy model cards | ![](off-2-legacy-models.png) |

## How these were taken, and what they do not show

- The app was driven by a temporary script injected through the Vite dev server (never committed), because the agent's process has no Accessibility grant and cannot click.
- The proof app had no microphone or Accessibility grant, and the agent does not answer system prompts. The step-4 Continue button stays disabled until both are granted, so the script called its handler directly to reach step 5. The legacy model screen was reached the same way from the legacy permission screen.
- The text in the try area comes from a French clip made with macOS `say`, sent through the existing `transcribe_audio_file` command. It travels the same path as a shortcut dictation (history entry, then `history-update-payload` event). A real voice through the global shortcut is left to Pierre's test.
- During the try, `paste_method` in the app's settings file read `none`. After leaving the step it read `ctrl_v` again.

## Layout rework after Pierre's macOS test (2026-12-18)

Linux tier 1: debug .deb of `feat/118-onboarding-5-steps` built with `VITE_DICTUS_ONBOARDING_V2=1` (build only, the flag stays off by default), run on Xvfb from an empty data dir, default window size 680x570, English locale. Dark mode through `GTK_THEME=Adwaita:dark`, which WebKitGTK maps to `prefers-color-scheme: dark`. Before is `a3f81df`, after is `799c180`. Moonshine V2 Tiny was picked from "Other models" to keep the download small.

### Light

| Step | Before | After |
| --- | --- | --- |
| 1. Welcome | ![](linux-layout/before-1-welcome-light.png) | ![](linux-layout/after-1-welcome-light.png) |
| 2. Language | ![](linux-layout/before-2-language-light.png) | ![](linux-layout/after-2-language-light.png) |
| 3. Model | ![](linux-layout/before-3-model-light.png) | ![](linux-layout/after-3-model-light.png) |
| 3. Other models open | ![](linux-layout/before-3b-others-light.png) | ![](linux-layout/after-3b-others-light.png) |
| 4. Permissions, model ready | ![](linux-layout/before-4b-permissions-ready-light.png) | ![](linux-layout/after-4b-permissions-ready-light.png) |
| 5. Try it | ![](linux-layout/before-5-try-light.png) | ![](linux-layout/after-5-try-light.png) |
| Done | ![](linux-layout/before-6-done-light.png) | ![](linux-layout/after-6-done-light.png) |

### Dark

| Step | Before | After |
| --- | --- | --- |
| 1. Welcome | ![](linux-layout/before-1-welcome-dark.png) | ![](linux-layout/after-1-welcome-dark.png) |
| 2. Language | ![](linux-layout/before-2-language-dark.png) | ![](linux-layout/after-2-language-dark.png) |
| 3. Model | ![](linux-layout/before-3-model-dark.png) | ![](linux-layout/after-3-model-dark.png) |
| 3. Other models open | not captured | ![](linux-layout/after-3b-others-dark.png) |
| 4. Permissions, model ready | ![](linux-layout/before-4b-permissions-ready-dark.png) | ![](linux-layout/after-4b-permissions-ready-dark.png) |
| 5. Try it | ![](linux-layout/before-5-try-dark.png) | ![](linux-layout/after-5-try-dark.png) |
| Done | ![](linux-layout/before-6-done-dark.png) | ![](linux-layout/after-6-done-dark.png) |
