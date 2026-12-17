import { listen } from "@tauri-apps/api/event";
import { commands, events } from "@/bindings";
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

// The pipeline reads the paste method once a transcription is done, after it
// saved the history entry. A recording still running or a transcription still
// in flight when the try ends would read the restored method, so the restore
// waits for it. These bound the wait; past them paste stays off a bit longer,
// which is the safe side.
const RECORDING_POLL_MS = 200;
const PIPELINE_TIMEOUT_MS = 60_000;
// The paste job runs on the main thread right after the history entry is saved.
const PASTE_DECISION_MS = 1_000;
// The settings store writes to disk on a debounced autosave (100 ms by
// default) and reports nothing back. The backup outlives the restore by ten
// times that, so a crash inside the window still finds it on next launch.
const DISK_WRITE_MS = 1_000;

let queue: Promise<void> = Promise.resolve();
const enqueue = (op: () => Promise<void>): Promise<void> => {
  const next = queue.then(op, op);
  queue = next.catch(() => undefined);
  return next;
};

const sleep = (ms: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, ms));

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

/**
 * Tracks whether a guided recording may still reach the paste step: busy from
 * the moment a recording is seen until its history entry or its error arrives.
 */
const pipeline = (() => {
  let busy = false;
  let waiters: Array<() => void> = [];
  let stop: (() => void) | null = null;

  const settle = () => {
    busy = false;
    waiters.forEach((resolve) => resolve());
    waiters = [];
  };

  return {
    start() {
      if (stop) return;
      const poll = setInterval(() => {
        commands
          .isRecording()
          .then((recording) => {
            if (recording) busy = true;
          })
          .catch(() => undefined);
      }, RECORDING_POLL_MS);
      const unlisteners = [
        events.historyUpdatePayload.listen((event) => {
          if (event.payload.action === "added") settle();
        }),
        listen("transcription-error", settle),
      ];
      stop = () => {
        clearInterval(poll);
        unlisteners.forEach((p) => p.then((fn) => fn()).catch(() => undefined));
      };
    },
    /** Cancels a recording still running, then waits for one in flight. */
    async drain(): Promise<boolean> {
      stop?.();
      stop = null;
      if (await commands.isRecording().catch(() => false)) {
        await commands.cancelOperation();
        settle();
        return false;
      }
      if (!busy) return false;
      await Promise.race([
        new Promise<void>((resolve) => waiters.push(resolve)),
        sleep(PIPELINE_TIMEOUT_MS),
      ]);
      settle();
      return true;
    },
  };
})();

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
    pipeline.start();
  });

export const endTestDictation = (): Promise<void> =>
  enqueue(async () => {
    const backup = readBackup();
    if (backup === null) return;
    if (await pipeline.drain()) {
      await sleep(PASTE_DECISION_MS);
    }
    await setPasteMethod(backup);
    await sleep(DISK_WRITE_MS);
    // A begin queued behind this end writes its own backup again.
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
