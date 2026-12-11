import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { relaunch } from "@tauri-apps/plugin-process";
import { platform } from "@tauri-apps/plugin-os";
import { Check, Keyboard, Loader2, Mic, RotateCw } from "lucide-react";
import { useModelStore } from "@/stores/modelStore";
import { useSettingsStore } from "@/stores/settingsStore";
import { Button } from "../../ui/Button";
import ModelCard, { type ModelCardStatus } from "../ModelCard";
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

const CARD_STATUS: Record<ModelPhase, ModelCardStatus> = {
  downloading: "downloading",
  verifying: "verifying",
  extracting: "extracting",
  ready: "active",
  failed: "downloadable",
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
        <div className="flex flex-col gap-2">
          <ModelCard
            model={model}
            variant="featured"
            status={CARD_STATUS[phase]}
            onSelect={() => undefined}
            downloadProgress={progress?.percentage ?? 0}
            downloadSpeed={speed}
            className="pointer-events-none"
          />
          {selection === "ok" && (
            <div className="flex items-center gap-2 text-emerald-400 text-sm">
              <Check className="w-4 h-4" />
              {t("permissions.modelReady")}
            </div>
          )}
          {selection === "failed" && (
            <div className="flex items-center gap-3 text-sm">
              <span className="text-red-400">
                {t("permissions.selectFailed")}
              </span>
              <Button
                variant="secondary"
                size="sm"
                onClick={() => setSelection("idle")}
              >
                {t("permissions.retry")}
              </Button>
            </div>
          )}
          {phase === "failed" && (
            <div className="flex items-center gap-3 text-sm">
              <span className="text-red-400">
                {t("permissions.downloadFailed")}
              </span>
              <Button variant="secondary" size="sm" onClick={onRetryDownload}>
                {t("permissions.retry")}
              </Button>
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
              className="w-full p-4 rounded-lg bg-white/5 border border-mid-gray/20 flex items-center gap-4"
            >
              <div className="p-3 rounded-full bg-logo-primary/20 shrink-0">
                <Icon className="w-6 h-6 text-logo-primary" />
              </div>
              <div className="flex-1 min-w-0 flex flex-col gap-1">
                <h3 className="font-medium text-text">
                  {t(`translation:onboarding.permissions.${kind}.title`)}
                </h3>
                <p className="text-sm text-text/60 mb-2">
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
