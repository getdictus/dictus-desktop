// Renders onboarding pieces in a plain browser for Playwright, with the Tauri
// IPC mocked. Every command lands in `window.__ipc`; a test overrides a
// command's answer through `window.__ipcOverrides` before the page loads.
import React, { useState } from "react";
import ReactDOM from "react-dom/client";
import { mockIPC } from "@tauri-apps/api/mocks";
import "@/App.css";
import "@/i18n";
import { TryStep } from "@/components/onboarding/v2/TryStep";
import { OnboardingV2Settings } from "@/components/settings/debug/OnboardingV2Settings";

type IpcCall = { cmd: string; args: Record<string, unknown> };

declare global {
  interface Window {
    __ipc: IpcCall[];
    __ipcOverrides?: Record<string, () => unknown>;
  }
}

const defaults: Record<string, unknown> = {
  get_app_settings: {
    paste_method: "ctrl_v",
    push_to_talk: false,
    app_language: "en",
    selected_language: "en",
    bindings: { transcribe: { current_binding: "ctrl+space" } },
  },
  get_available_microphones: [],
  get_available_output_devices: [],
  is_recording: false,
};

window.__ipc = [];
mockIPC(
  (cmd, args) => {
    window.__ipc.push({ cmd, args: (args ?? {}) as Record<string, unknown> });
    const override = window.__ipcOverrides?.[cmd];
    if (override) return override();
    return defaults[cmd] ?? null;
  },
  { shouldMockEvents: true },
);

const TryHarness: React.FC = () => {
  const [mounted, setMounted] = useState(true);
  return (
    <>
      <button type="button" onClick={() => setMounted(false)}>
        unmount
      </button>
      {mounted && <TryStep onNext={() => setMounted(false)} />}
    </>
  );
};

const view = new URLSearchParams(location.search).get("view");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  view === "try" ? (
    <TryHarness />
  ) : (
    <>
      <button type="button">before</button>
      <OnboardingV2Settings />
      <button type="button">after</button>
    </>
  ),
);
