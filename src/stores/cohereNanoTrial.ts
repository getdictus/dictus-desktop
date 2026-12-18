// The Debug switch for the Cohere Nano trial. Kept free of Tauri, i18n and toast
// imports so the error handling can be tested on its own; settingsStore wires it.

/** What the backend command returns (tauri-specta returns errors, it does not throw). */
export type TrialCommandResult =
  | { status: "ok"; data: null }
  | { status: "error"; error: string };

export type TrialErrorKey =
  | "settings.debug.cohereNanoTrial.errors.busy"
  | "settings.debug.cohereNanoTrial.errors.noModel"
  | "settings.debug.cohereNanoTrial.errors.failed";

/** The translated message for a command error, from the prefix the backend puts on it. */
export function trialErrorKey(error: string): TrialErrorKey {
  if (error.startsWith("trial_busy:")) {
    return "settings.debug.cohereNanoTrial.errors.busy";
  }
  if (error.startsWith("trial_no_model:")) {
    return "settings.debug.cohereNanoTrial.errors.noModel";
  }
  return "settings.debug.cohereNanoTrial.errors.failed";
}

export interface TrialDeps {
  change: (enabled: boolean) => Promise<TrialCommandResult>;
  /** Reload the settings from the backend, so the switch shows the real state. */
  refresh: () => Promise<void>;
  notify: (key: TrialErrorKey, error: string) => void;
}

/** Turn the trial on or off. On error the settings are reloaded and a message shown. */
export async function applyCohereNanoTrial(
  enabled: boolean,
  deps: TrialDeps,
): Promise<void> {
  const result = await deps.change(enabled);
  if (result.status === "ok") {
    return;
  }
  console.error("Cohere Nano trial switch failed:", result.error);
  await deps.refresh();
  deps.notify(trialErrorKey(result.error), result.error);
}
