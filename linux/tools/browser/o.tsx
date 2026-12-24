import React from "react";
import ReactDOM from "react-dom/client";
import { mockIPC } from "@tauri-apps/api/mocks";
import { emit } from "@tauri-apps/api/event";
const w = window as any; w.cancels = 0;
mockIPC((cmd) => { if (cmd === "cancel_operation") w.cancels++; return cmd === "get_app_settings" ? { app_language: "en" } : null; }, { shouldMockEvents: true });
w.__emit = emit;
const { default: O } = await import("@/overlay/RecordingOverlay");
ReactDOM.createRoot(document.getElementById("root")!).render(<O />);
