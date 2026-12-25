import React, { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { ModelInfo } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { useModelStore } from "@/stores/modelStore";
import { DoneStep } from "./DoneStep";
import { LanguageStep } from "./LanguageStep";
import { ModelStep } from "./ModelStep";
import { PermissionsStep } from "./PermissionsStep";
import { TryStep } from "./TryStep";
import { WelcomeStep } from "./WelcomeStep";
import { dictationLanguageForLocale } from "./languages";

// One screen at a time, in this order. The model step hands its choice to the
// permission step, which is why the model id travels with the step.
type Step =
  | { name: "welcome" }
  | { name: "language" }
  | { name: "model" }
  | { name: "permissions"; modelId: string }
  | { name: "try" }
  | { name: "done" };

interface OnboardingFlowProps {
  onFinish: () => void;
}

/** The 5-step onboarding of #118, shown only when its flag is on. */
export const OnboardingFlow: React.FC<OnboardingFlowProps> = ({ onFinish }) => {
  const { getSetting, updateSetting } = useSettings();
  const downloadModel = useModelStore((s) => s.downloadModel);
  const [step, setStep] = useState<Step>({ name: "welcome" });
  const [language, setLanguage] = useState("en");
  const [downloadFailed, setDownloadFailed] = useState(false);

  // Prefill the language: the saved one if the user already picked one
  // (preview from Settings), else the app language, which defaults to the
  // system locale.
  const savedLanguage = getSetting("selected_language");
  const appLanguage = getSetting("app_language");
  useEffect(() => {
    setLanguage(
      savedLanguage && savedLanguage !== "auto"
        ? savedLanguage
        : dictationLanguageForLocale(appLanguage ?? navigator.language),
    );
  }, [savedLanguage, appLanguage]);

  // A download of the chosen model can fail or be cancelled whoever started
  // it: this flow, or an earlier visit that is reused below. The backend
  // reports both as events, which reach this listener either way.
  const watchedModel = step.name === "permissions" ? step.modelId : null;
  useEffect(() => {
    if (!watchedModel) return;
    const unlisteners = [
      listen<{ model_id: string }>("model-download-failed", (event) => {
        if (event.payload.model_id === watchedModel) setDownloadFailed(true);
      }),
      listen<string>("model-download-cancelled", (event) => {
        if (event.payload === watchedModel) setDownloadFailed(true);
      }),
    ];
    return () => {
      unlisteners.forEach((p) => p.then((fn) => fn()));
    };
  }, [watchedModel]);

  const startDownload = (modelId: string) => {
    setDownloadFailed(false);
    downloadModel(modelId).then((ok) => setDownloadFailed(!ok));
  };

  const chooseModel = (model: ModelInfo) => {
    setDownloadFailed(false);
    if (
      !model.is_downloaded &&
      !(model.id in useModelStore.getState().downloadingModels)
    ) {
      startDownload(model.id);
    }
    setStep({ name: "permissions", modelId: model.id });
  };

  const screen = (() => {
    switch (step.name) {
      case "welcome":
        return <WelcomeStep onNext={() => setStep({ name: "language" })} />;
      case "language":
        return (
          <LanguageStep
            language={language}
            onChange={setLanguage}
            onBack={() => setStep({ name: "welcome" })}
            onNext={() => {
              void updateSetting("selected_language", language);
              setStep({ name: "model" });
            }}
          />
        );
      case "model":
        return (
          <ModelStep
            language={language}
            onBack={() => setStep({ name: "language" })}
            onChosen={chooseModel}
          />
        );
      case "permissions":
        return (
          <PermissionsStep
            modelId={step.modelId}
            downloadFailed={downloadFailed}
            onRetryDownload={() => startDownload(step.modelId)}
            onNext={() => setStep({ name: "try" })}
          />
        );
      case "try":
        return <TryStep onNext={() => setStep({ name: "done" })} />;
      case "done":
        return <DoneStep onFinish={onFinish} />;
    }
  })();

  return <div className="h-screen w-screen select-none">{screen}</div>;
};
