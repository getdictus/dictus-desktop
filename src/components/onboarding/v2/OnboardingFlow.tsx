import React, { useEffect, useState } from "react";
import { locale } from "@tauri-apps/plugin-os";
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
  // (preview from Settings), else the system locale.
  const savedLanguage = getSetting("selected_language");
  useEffect(() => {
    if (savedLanguage && savedLanguage !== "auto") {
      setLanguage(savedLanguage);
      return;
    }
    locale()
      .then((systemLocale) =>
        setLanguage(dictationLanguageForLocale(systemLocale)),
      )
      .catch(() => undefined);
  }, [savedLanguage]);

  const startDownload = (modelId: string) => {
    setDownloadFailed(false);
    downloadModel(modelId).then((ok) => setDownloadFailed(!ok));
  };

  const chooseModel = (model: ModelInfo) => {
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
