// Renders the real recording overlay in a plain browser for Playwright, with
// the Tauri IPC mocked. A test sends the backend's events with `__emit`, reads
// the number of cancel commands in `__cancels`, and can slow the settings read
// that `show-overlay` waits for with `__settingsDelayMs`.
import React from "react";
import ReactDOM from "react-dom/client";
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";

declare global {
  interface Window {
    __emit: typeof emit;
    __cancels: number;
    __settingsDelayMs: number;
  }
}

window.__cancels = 0;
window.__settingsDelayMs = 0;

mockIPC(
  async (cmd) => {
    if (cmd === "cancel_operation") window.__cancels++;
    if (cmd !== "get_app_settings") return null;
    await new Promise((done) => setTimeout(done, window.__settingsDelayMs));
    return { app_language: "en" };
  },
  { shouldMockEvents: true },
);
window.__emit = emit;

const { default: RecordingOverlay } = await import(
  "@/overlay/RecordingOverlay"
);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <RecordingOverlay />,
);
