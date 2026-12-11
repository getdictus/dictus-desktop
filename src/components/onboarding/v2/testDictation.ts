import { commands } from "@/bindings";
import type { PasteMethod } from "@/bindings";
import { useSettingsStore } from "@/stores/settingsStore";

// The guided try must never type into another app, whatever window has focus.
// While it runs, the paste method is set to "none": the pipeline still records,
// transcribes and saves to history, and the onboarding shows the text from the
// history event. The user's paste method is kept in localStorage until it is
// restored, so a crash or a quit during the try is repaired on next launch.
//
// Begin and end run one after the other through a queue, so a mount, unmount
// and remount (React StrictMode, or a quick back and forth) always ends in the
// state of the last call.

const BACKUP_KEY = "dictus.onboarding.pasteMethodBackup";

let queue: Promise<void> = Promise.resolve();
const enqueue = (op: () => Promise<void>): Promise<void> => {
  const next = queue.then(op, op);
  queue = next.catch(() => undefined);
  return next;
};

const readBackup = (): PasteMethod | null => {
  try {
    return localStorage.getItem(BACKUP_KEY) as PasteMethod | null;
  } catch {
    return null;
  }
};

const setPasteMethod = async (method: PasteMethod): Promise<void> => {
  const result = await commands.changePasteMethodSetting(method);
  if (result.status !== "ok") {
    throw new Error(result.error);
  }
  await useSettingsStore.getState().refreshSettings();
};

/** Routes dictation to nowhere but history. Rejects if that is not ensured. */
export const beginTestDictation = (): Promise<void> =>
  enqueue(async () => {
    if (readBackup() === null) {
      const result = await commands.getAppSettings();
      if (result.status !== "ok") {
        throw new Error(result.error);
      }
      localStorage.setItem(BACKUP_KEY, result.data.paste_method ?? "ctrl_v");
    }
    await setPasteMethod("none");
  });

export const endTestDictation = (): Promise<void> =>
  enqueue(async () => {
    const backup = readBackup();
    if (backup === null) return;
    await setPasteMethod(backup);
    try {
      localStorage.removeItem(BACKUP_KEY);
    } catch {
      // The next launch restores the same value again: harmless.
    }
  });

/** Called once at startup: repairs a try that never reached its end. */
export const restoreInterruptedTestDictation = (): void => {
  if (readBackup() === null) return;
  endTestDictation().catch((e) =>
    console.warn("Failed to restore the paste method after onboarding:", e),
  );
};
