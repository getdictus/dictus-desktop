import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { relaunch } from "@tauri-apps/plugin-process";
import { platform } from "@tauri-apps/plugin-os";
import { Check, Keyboard, Loader2, Mic, RotateCw } from "lucide-react";
import { useModelStore } from "@/stores/modelStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { Button } from "../../ui/Button";
import { getTranslatedModelName } from "@/lib/utils/modelTranslation";
import { StepFrame } from "./StepFrame";
import {
  usePermissions,
  type PermissionKind,
  type PermissionStatus,
} from "./usePermissions";

type ModelPhase =
  | "downloading"
  | "verifying"
  | "extracting"
  | "ready"
  | "failed";

const useModelPhase = (modelId: string, failed: boolean): ModelPhase => {
  const downloaded = useModelStore(
    (s) => s.models.find((m) => m.id === modelId)?.is_downloaded ?? false,
  );
  const downloading = useModelStore((s) => modelId in s.downloadingModels);
  const extracting = useModelStore((s) => modelId in s.extractingModels);
  if (downloaded) return "ready";
  if (failed) return "failed";
  if (extracting) return "extracting";
  if (downloading) return "downloading";
  // Verifying, or the short gap between "download complete" and the refreshed
  // model list that marks it downloaded.
  return "verifying";
};

const ICONS: Record<PermissionKind, typeof Mic> = {
  microphone: Mic,
  accessibility: Keyboard,
};

interface PermissionsStepProps {
  modelId: string;
  downloadFailed: boolean;
  onRetryDownload: () => void;
  onNext: () => void;
}

export const PermissionsStep: React.FC<PermissionsStepProps> = ({
  modelId,
  downloadFailed,
  onRetryDownload,
  onNext,
}) => {
  const { t } = useTranslation(["onboarding", "translation"]);
  const { t: tDefault } = useTranslation();
  const model = useModelStore((s) => s.models.find((m) => m.id === modelId));
  const progress = useModelStore((s) => s.downloadProgress[modelId]);
  const speed = useModelStore((s) => s.downloadStats[modelId]?.speed);
  const selectModel = useModelStore((s) => s.selectModel);
  const refreshAudioDevices = useSettingsStore((s) => s.refreshAudioDevices);
  const phase = useModelPhase(modelId, downloadFailed);
  const { required, statuses, allGranted, request, showRestartHint } =
    usePermissions();
  const [selection, setSelection] = useState<
    "idle" | "loading" | "ok" | "failed"
  >("idle");

  // Make the model active as soon as it is on disk, so the try step can use it.
  useEffect(() => {
    if (phase !== "ready" || selection !== "idle") return;
    setSelection("loading");
    selectModel(modelId).then((ok) => setSelection(ok ? "ok" : "failed"));
  }, [phase, selection, modelId, selectModel]);

  useEffect(() => {
    if (statuses.microphone === "granted") void refreshAudioDevices();
  }, [statuses.microphone, refreshAudioDevices]);

  const canContinue = allGranted && selection === "ok";
  const isWindows = platform() === "windows";

  const renderStatus = (kind: PermissionKind, status?: PermissionStatus) => {
    if (status === "granted") {
      return (
        <div className="flex items-center gap-2 text-emerald-400 text-sm">
          <Check className="w-4 h-4" />
          {t("translation:onboarding.permissions.granted")}
        </div>
      );
    }
    if (status === "waiting" || status === "checking") {
      return (
        <div className="flex flex-col gap-2">
          <div className="flex items-center gap-2 text-text/50 text-sm">
            <Loader2 className="w-4 h-4 animate-spin" />
            {t("translation:onboarding.permissions.waiting")}
          </div>
          {kind === "accessibility" && showRestartHint && (
            <>
              <p className="text-xs text-text/40">
                {t(
                  "translation:onboarding.permissions.accessibility.restartHint",
                )}
              </p>
              <Button
                size="sm"
                className="flex items-center gap-1.5 w-fit"
                onClick={() => relaunch()}
              >
                <RotateCw className="w-3 h-3" />
                {t("translation:onboarding.permissions.accessibility.restart")}
              </Button>
            </>
          )}
        </div>
      );
    }
    return (
      <Button onClick={() => request(kind)}>
        {kind === "microphone" && isWindows
          ? t("translation:accessibility.openSettings")
          : t("translation:onboarding.permissions.grant")}
      </Button>
    );
  };

  const renderModelStatus = () => {
    if (phase === "failed" || selection === "failed") {
      return (
        <span className="flex items-center gap-2">
          <span className="text-red-400">
            {phase === "failed"
              ? t("permissions.downloadFailed")
              : t("permissions.selectFailed")}
          </span>
          <Button
            variant="secondary"
            size="sm"
            onClick={
              phase === "failed" ? onRetryDownload : () => setSelection("idle")
            }
          >
            {t("permissions.retry")}
          </Button>
        </span>
      );
    }
    if (selection === "ok") {
      return (
        <span className="flex items-center gap-1.5 text-emerald-400">
          <Check className="w-4 h-4" />
          {t("permissions.modelReady")}
        </span>
      );
    }
    if (phase === "downloading") {
      return (
        <span className="text-text/50 tabular-nums">
          {t("translation:modelSelector.downloading", {
            percentage: Math.round(progress?.percentage ?? 0),
          })}
          {speed !== undefined &&
            speed > 0 &&
            ` · ${t("translation:modelSelector.downloadSpeed", {
              speed: speed.toFixed(1),
            })}`}
        </span>
      );
    }
    return (
      <span className="text-text/50">
        {phase === "extracting"
          ? t("translation:modelSelector.extractingGeneric")
          : t("translation:modelSelector.verifyingGeneric")}
      </span>
    );
  };

  return (
    <StepFrame
      position={4}
      title={
        required.length > 0
          ? t("permissions.title")
          : t("permissions.titleNone")
      }
      actions={
        <>
          {!canContinue && (
            <span className="text-xs text-text/50 me-auto">
              {allGranted
                ? t("permissions.waitingForModel")
                : t("permissions.waitingForPermissions")}
            </span>
          )}
          <Button size="lg" onClick={onNext} disabled={!canContinue}>
            {t("continue")}
          </Button>
        </>
      }
    >
      {model && (
        <div className="w-full rounded-lg border border-mid-gray/20 p-3 flex flex-col gap-2">
          <div className="flex items-center justify-between gap-3 text-sm">
            <span className="font-medium text-text">
              {getTranslatedModelName(model, tDefault)}
            </span>
            {renderModelStatus()}
          </div>
          {phase !== "ready" && phase !== "failed" && (
            <div className="h-1.5 bg-mid-gray/20 rounded-full overflow-hidden">
              <div
                className={`h-full bg-logo-primary rounded-full transition-all duration-300 ${
                  phase === "downloading" ? "" : "w-full animate-pulse"
                }`}
                style={
                  phase === "downloading"
                    ? { width: `${progress?.percentage ?? 0}%` }
                    : undefined
                }
              />
            </div>
          )}
        </div>
      )}

      {required.length === 0 ? (
        <p className="text-sm text-text/60 text-center">
          {t("permissions.noneNeeded")}
        </p>
      ) : (
        required.map((kind) => {
          const Icon = ICONS[kind];
          return (
            <div
              key={kind}
              className="w-full p-3 rounded-lg bg-white/5 border border-mid-gray/20 flex items-center gap-3"
            >
              <div className="p-2 rounded-full bg-logo-primary/20 shrink-0">
                <Icon className="w-5 h-5 text-logo-primary" />
              </div>
              <div className="flex-1 min-w-0 flex flex-col items-start gap-1">
                <h3 className="font-medium text-text">
                  {t(`translation:onboarding.permissions.${kind}.title`)}
                </h3>
                <p className="text-xs text-text/60 mb-1">
                  {t(`translation:onboarding.permissions.${kind}.description`)}
                </p>
                {renderStatus(kind, statuses[kind])}
              </div>
            </div>
          );
        })
      )}
    </StepFrame>
  );
};
