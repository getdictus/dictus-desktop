// Renders the real SoundPackPicker in a plain browser for Playwright, with the
// Tauri IPC mocked. Every command lands in `window.__ipc`.
// `?pack=` is the stored pack, `?disabled` renders the setting disabled.
import ReactDOM from "react-dom/client";
import { mockIPC } from "@tauri-apps/api/mocks";
import "@/i18n";
import "@/App.css";
import { SoundPackPicker } from "@/components/settings/SoundPackPicker";

type IpcCall = { cmd: string; args: Record<string, unknown> };

declare global {
  interface Window {
    __ipc: IpcCall[];
  }
}

const params = new URLSearchParams(location.search);

window.__ipc = [];
mockIPC(
  (cmd, args) => {
    window.__ipc.push({ cmd, args: (args ?? {}) as Record<string, unknown> });
    if (cmd === "get_app_settings") {
      return {
        app_language: "en",
        audio_feedback: true,
        sound_theme: params.get("pack") ?? "bois",
      };
    }
    return null;
  },
  { shouldMockEvents: true },
);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <div className="p-8">
    <button type="button">before</button>
    <SoundPackPicker disabled={params.has("disabled")} />
    <button type="button">after</button>
  </div>,
);
