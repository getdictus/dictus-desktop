import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  commands,
  type MeetingError,
  type MeetingStatus,
  type Track,
  type TrackReport,
} from "@/bindings";
import { Button } from "../../ui/Button";
import { SettingContainer } from "../../ui/SettingContainer";
import { ToggleSwitch } from "../../ui/ToggleSwitch";

// Switch for meeting recording (#123). Off by default, stored in the
// webview's localStorage like the onboarding switch, so turning it on changes
// no persisted setting. While it is off, nothing here calls the backend.
const FLAG_KEY = "dictus.flags.meetingRecording";

const isMeetingRecordingEnabled = (): boolean => {
  try {
    return localStorage.getItem(FLAG_KEY) === "1";
  } catch {
    return false;
  }
};

const setMeetingRecordingEnabled = (enabled: boolean): void => {
  try {
    if (enabled) {
      localStorage.setItem(FLAG_KEY, "1");
    } else {
      localStorage.removeItem(FLAG_KEY);
    }
  } catch (e) {
    console.warn("Failed to store the meeting recording flag:", e);
  }
};

export const MeetingRecordingSettings: React.FC = () => {
  const { t } = useTranslation();
  const [enabled, setEnabled] = useState(isMeetingRecordingEnabled);

  return (
    <>
      <ToggleSwitch
        checked={enabled}
        onChange={(next) => {
          setMeetingRecordingEnabled(next);
          setEnabled(isMeetingRecordingEnabled());
        }}
        label={t("settings.debug.meeting.flag.label")}
        description={t("settings.debug.meeting.flag.description")}
        descriptionMode="tooltip"
        grouped={true}
      />
      {enabled && <MeetingRecorder />}
    </>
  );
};

const POLL_MS = 250;

const formatDuration = (ms: number): string => {
  const total = Math.floor(ms / 1000);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const mmss = `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  return h > 0 ? `${h}:${mmss}` : mmss;
};

// Peak level (0..1) to a bar width, on a -60..0 dBFS scale.
const levelPercent = (level: number): number => {
  const db = 20 * Math.log10(Math.max(level, 1e-5));
  return Math.min(100, Math.max(0, ((db + 60) / 60) * 100));
};

/**
 * Start/Stop, timer, the two levels and the folder. Leaving the Debug page or
 * turning the switch off stops the recording. Closing the window only hides
 * it (the app keeps running in the tray), so the recording goes on until Stop
 * or quit, which the backend handles.
 */
const MeetingRecorder: React.FC = () => {
  const { t } = useTranslation();
  const [status, setStatus] = useState<MeetingStatus | null>(null);
  const [error, setError] = useState<MeetingError | null>(null);
  const [busy, setBusy] = useState(false);
  const recording = status?.state === "recording";

  const refresh = useCallback(async () => {
    const result = await commands.meetingRecordingStatus();
    if (result.status === "ok") setStatus(result.data);
  }, []);

  useEffect(() => {
    void refresh();
    return () => {
      void commands.stopMeetingRecording();
    };
  }, [refresh]);

  useEffect(() => {
    if (!recording) return;
    const id = window.setInterval(() => void refresh(), POLL_MS);
    return () => window.clearInterval(id);
  }, [recording, refresh]);

  const start = async () => {
    setBusy(true);
    setError(null);
    setStatus({ state: "opening" });
    const result = await commands.startMeetingRecording();
    if (result.status === "ok") {
      setStatus(result.data);
    } else {
      setError(result.error);
      await refresh();
    }
    setBusy(false);
  };

  const stop = async () => {
    setBusy(true);
    const result = await commands.stopMeetingRecording();
    if (result.status === "ok") setStatus(result.data);
    setBusy(false);
  };

  const trackName = (track: Track) =>
    t(`settings.debug.meeting.tracks.${track}`);

  const errorText = (e: MeetingError): string => {
    switch (e.kind) {
      case "already_recording":
        return t("settings.debug.meeting.errors.alreadyRecording");
      case "low_disk_space":
        return t("settings.debug.meeting.errors.lowDiskSpace", {
          available: e.available_mb,
          required: e.required_mb,
        });
      case "no_device":
        return t("settings.debug.meeting.errors.noDevice", {
          track: trackName(e.track),
        });
      case "open_timed_out":
        return t("settings.debug.meeting.errors.openTimedOut", {
          track: trackName(e.track),
          seconds: e.seconds,
        });
      case "open_failed":
        return t("settings.debug.meeting.errors.openFailed", {
          track: trackName(e.track),
          message: e.message,
        });
      case "io":
        return t("settings.debug.meeting.errors.io", { message: e.message });
    }
  };

  const report =
    status?.state === "recording"
      ? status.report
      : status?.state === "idle"
        ? status.last
        : null;

  return (
    <SettingContainer
      title={t("settings.debug.meeting.recorder.title")}
      description={t("settings.debug.meeting.recorder.description")}
      descriptionMode="inline"
      layout="stacked"
      grouped={true}
    >
      <div className="space-y-3">
        <div className="flex items-center gap-3">
          {recording ? (
            <Button variant="danger" onClick={stop} disabled={busy}>
              {t("settings.debug.meeting.stop")}
            </Button>
          ) : (
            <Button variant="primary" onClick={start} disabled={busy}>
              {t("settings.debug.meeting.start")}
            </Button>
          )}
          {recording && (
            <span
              className="flex items-center gap-2 text-sm font-medium text-red-500"
              role="status"
            >
              <span className="w-2.5 h-2.5 rounded-full bg-red-500 animate-pulse" />
              {t("settings.debug.meeting.recording")}
              <span className="font-mono tabular-nums">
                {formatDuration(status.report.elapsed_ms)}
              </span>
            </span>
          )}
        </div>

        {status?.state === "opening" && (
          <p className="text-sm text-text/70">
            {t("settings.debug.meeting.opening")}
          </p>
        )}

        {error && (
          <p className="text-sm text-red-500" role="alert">
            {errorText(error)}
          </p>
        )}

        {report && (
          <div className="space-y-2">
            {!recording && (
              <p className="text-sm text-text/70">
                {t("settings.debug.meeting.last", {
                  duration: formatDuration(report.elapsed_ms),
                })}
              </p>
            )}
            <TrackRow
              name={trackName("me")}
              report={report.me}
              live={recording}
            />
            <TrackRow
              name={trackName("others")}
              report={report.others}
              live={recording}
            />
            <div className="text-xs text-text/70">
              {t("settings.debug.meeting.folder")}
            </div>
            <div className="px-2 py-2 bg-mid-gray/10 border border-mid-gray/80 rounded-lg text-xs font-mono break-all select-text cursor-text">
              {report.folder}
            </div>
          </div>
        )}
      </div>
    </SettingContainer>
  );
};

const TrackRow: React.FC<{
  name: string;
  report: TrackReport;
  live: boolean;
}> = ({ name, report, live }) => {
  const { t } = useTranslation();
  const notes = [
    report.lost_ms > 0 &&
      t("settings.debug.meeting.lost", { ms: report.lost_ms }),
    report.stream_errors > 0 &&
      t("settings.debug.meeting.streamErrors", {
        count: report.stream_errors,
      }),
    report.error,
  ].filter(Boolean);

  return (
    <div className="space-y-1">
      <div className="flex items-center gap-3 text-sm">
        <span className="w-16 shrink-0 font-medium">{name}</span>
        <div
          className="flex-1 h-2 rounded-full bg-mid-gray/20 overflow-hidden"
          role="meter"
          aria-label={name}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={Math.round(levelPercent(live ? report.level : 0))}
        >
          <div
            className="h-full bg-logo-primary transition-[width] duration-100"
            style={{ width: `${live ? levelPercent(report.level) : 0}%` }}
          />
        </div>
        <span className="w-14 shrink-0 text-end font-mono text-xs tabular-nums">
          {formatDuration(report.written_ms)}
        </span>
      </div>
      <div className="ps-[4.75rem] text-xs text-text/60 break-all">
        {report.device}
        {notes.length > 0 && (
          <span className="text-red-500"> · {notes.join(" · ")}</span>
        )}
      </div>
    </div>
  );
};
