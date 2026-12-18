// Renders the recording overlay in a plain browser for Playwright, with the
// Tauri IPC mocked. The app language comes from `?lang=`; a test drives the
// overlay through `window.__emit`, as the backend does with its events.
import React from "react";
import ReactDOM from "react-dom/client";
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";

declare global {
  interface Window {
    __emit: typeof emit;
  }
}

const lang = new URLSearchParams(location.search).get("lang") ?? "en";

mockIPC((cmd) => (cmd === "get_app_settings" ? { app_language: lang } : null), {
  shouldMockEvents: true,
});
window.__emit = emit;

const { default: RecordingOverlay } = await import(
  "@/overlay/RecordingOverlay"
);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <RecordingOverlay />,
);
