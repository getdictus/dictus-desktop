import { useCallback, useEffect, useRef, useState } from "react";
import { platform } from "@tauri-apps/plugin-os";
import {
  checkAccessibilityPermission,
  checkMicrophonePermission,
  requestAccessibilityPermission,
  requestMicrophonePermission,
} from "tauri-plugin-macos-permissions-api";
import { commands } from "@/bindings";

export type PermissionKind = "microphone" | "accessibility";
export type PermissionStatus = "checking" | "needed" | "waiting" | "granted";

// Which permissions each OS asks for. Linux asks for none, so the step only
// shows the download there.
const REQUIRED: Record<string, PermissionKind[]> = {
  macos: ["microphone", "accessibility"],
  windows: ["microphone"],
};

const RESTART_HINT_DELAY_MS = 8000;

const readStatuses = async (
  kinds: PermissionKind[],
): Promise<Partial<Record<PermissionKind, boolean>>> => {
  if (platform() === "windows") {
    const status = await commands.getWindowsMicrophonePermissionStatus();
    return {
      microphone: !status.supported || status.overall_access !== "denied",
    };
  }
  const [microphone, accessibility] = await Promise.all([
    kinds.includes("microphone") ? checkMicrophonePermission() : true,
    kinds.includes("accessibility") ? checkAccessibilityPermission() : true,
  ]);
  return { microphone, accessibility };
};

/**
 * Permission state for the onboarding's permission step. Polls once a second
 * after a request until everything required is granted, and initialises the
 * input system and global shortcuts as soon as Accessibility is granted, as the
 * legacy permission screen does.
 */
export const usePermissions = () => {
  const [required] = useState<PermissionKind[]>(
    () => REQUIRED[platform()] ?? [],
  );
  const [statuses, setStatuses] = useState<
    Partial<Record<PermissionKind, PermissionStatus>>
  >(() => Object.fromEntries(required.map((k) => [k, "checking"])));
  const [showRestartHint, setShowRestartHint] = useState(false);
  const pollingRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const hintTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const refresh = useCallback(async () => {
    if (required.length === 0) return true;
    const granted = await readStatuses(required);
    if (granted.accessibility) {
      Promise.all([
        commands.initializeEnigo(),
        commands.initializeShortcuts(),
      ]).catch((e) => console.warn("Failed to initialize input:", e));
    }
    setStatuses((prev) =>
      Object.fromEntries(
        required.map((k) => [
          k,
          granted[k] ? "granted" : prev[k] === "waiting" ? "waiting" : "needed",
        ]),
      ),
    );
    return required.every((k) => granted[k]);
  }, [required]);

  const stopPolling = () => {
    if (pollingRef.current) clearInterval(pollingRef.current);
    pollingRef.current = null;
  };

  useEffect(() => {
    refresh().catch((e) => {
      console.warn("Failed to check permissions:", e);
      setStatuses(Object.fromEntries(required.map((k) => [k, "needed"])));
    });
    return () => {
      stopPolling();
      if (hintTimerRef.current) clearTimeout(hintTimerRef.current);
    };
  }, [refresh, required]);

  const request = async (kind: PermissionKind) => {
    if (kind === "microphone") {
      if (platform() === "windows") {
        await commands.openMicrophonePrivacySettings();
      } else {
        await requestMicrophonePermission();
      }
    } else {
      await requestAccessibilityPermission();
      // macOS often needs a restart before it reports Accessibility as granted.
      hintTimerRef.current = setTimeout(
        () => setShowRestartHint(true),
        RESTART_HINT_DELAY_MS,
      );
    }
    setStatuses((prev) => ({ ...prev, [kind]: "waiting" }));
    if (pollingRef.current) return;
    pollingRef.current = setInterval(() => {
      refresh()
        .then((allGranted) => allGranted && stopPolling())
        .catch((e) => console.warn("Failed to poll permissions:", e));
    }, 1000);
  };

  const allGranted = required.every((k) => statuses[k] === "granted");

  return { required, statuses, allGranted, request, showRestartHint };
};
