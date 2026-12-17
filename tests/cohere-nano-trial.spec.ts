import { test, expect } from "@playwright/test";
import {
  applyCohereNanoTrial,
  type TrialCommandResult,
  type TrialErrorKey,
} from "../src/stores/cohereNanoTrial";

// The function the settings store calls for the Debug switch, with the backend
// command simulated. The store passes Tauri's command, refreshSettings and a
// translated toast; here they are recorded.
async function run(enabled: boolean, result: TrialCommandResult) {
  const calls: string[] = [];
  const notified: TrialErrorKey[] = [];
  await applyCohereNanoTrial(enabled, {
    change: async (value) => {
      calls.push(`change:${value}`);
      return result;
    },
    refresh: async () => {
      calls.push("refresh");
    },
    notify: (key) => {
      calls.push("notify");
      notified.push(key);
    },
  });
  return { calls, notified };
}

test.describe("Cohere Nano trial switch errors", () => {
  test("busy slot: settings reloaded, then the retry message", async () => {
    const { calls, notified } = await run(false, {
      status: "error",
      error: "trial_busy: a model is still loading, nothing was changed",
    });
    expect(calls).toEqual(["change:false", "refresh", "notify"]);
    expect(notified).toEqual(["settings.debug.cohereNanoTrial.errors.busy"]);
  });

  test("trial off with no model: settings reloaded, then the select-a-model message", async () => {
    const { calls, notified } = await run(false, {
      status: "error",
      error:
        "trial_no_model: the Cohere Nano trial is off, but no model could be selected: no downloaded model to go back to",
    });
    expect(calls).toEqual(["change:false", "refresh", "notify"]);
    expect(notified).toEqual(["settings.debug.cohereNanoTrial.errors.noModel"]);
  });

  test("success: no reload, no message", async () => {
    const { calls, notified } = await run(true, { status: "ok", data: null });
    expect(calls).toEqual(["change:true"]);
    expect(notified).toEqual([]);
  });
});
