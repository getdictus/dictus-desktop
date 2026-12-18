import React from "react";
import { useTranslation } from "react-i18next";
import { ChevronRight } from "lucide-react";
import type { ModelInfo } from "@/bindings";
import { formatModelSize } from "@/lib/utils/format";
import { useModelStore } from "@/stores/modelStore";
import { Button } from "../../ui/Button";
import ModelCard from "../ModelCard";
import { BackLink, StepFrame } from "./StepFrame";
import { languageName } from "./languages";
import { recommendModel } from "./recommendModel";

interface ModelStepProps {
  language: string;
  onBack: () => void;
  /** The flow starts the download, if the model needs one, and moves on. */
  onChosen: (model: ModelInfo) => void;
}

export const ModelStep: React.FC<ModelStepProps> = ({
  language,
  onBack,
  onChosen,
}) => {
  const { t, i18n } = useTranslation("onboarding");
  const models = useModelStore((s) => s.models);
  const recommended = recommendModel(models, language);

  const others = models
    .filter((m) => m.id !== recommended?.id)
    .sort((a, b) => a.size_mb - b.size_mb);

  return (
    <StepFrame
      position={3}
      title={t("model.title")}
      body={t("model.body", {
        language: languageName(language, i18n.language),
      })}
      action={
        recommended && (
          <Button size="lg" onClick={() => onChosen(recommended)} autoFocus>
            {recommended.is_downloaded
              ? t("model.useDownloaded")
              : t("model.download", {
                  size: formatModelSize(recommended.size_mb),
                })}
          </Button>
        )
      }
      secondary={<BackLink onClick={onBack} />}
    >
      {recommended && (
        // The card is information only: the single action is the button below.
        <div className="pointer-events-none">
          <ModelCard
            model={recommended}
            variant="featured"
            status={recommended.is_downloaded ? "available" : "downloadable"}
            onSelect={() => undefined}
          />
        </div>
      )}

      <details
        className="group"
        onToggle={(e) => {
          // The list opens below the fold: bring it into view.
          if (e.currentTarget.open) {
            e.currentTarget.scrollIntoView({
              behavior: "smooth",
              block: "start",
            });
          }
        }}
      >
        <summary className="flex items-center justify-center gap-1 cursor-pointer text-sm text-text/70 hover:text-text list-none select-none">
          <ChevronRight className="w-4 h-4 transition-transform group-open:rotate-90" />
          {t("model.otherModels")}
        </summary>
        <p className="text-xs text-text/50 text-center mt-2 mb-3">
          {t("model.otherModelsHint")}
        </p>
        <div className="flex flex-col gap-3">
          {others.map((model) => (
            <ModelCard
              key={model.id}
              model={model}
              status={model.is_downloaded ? "available" : "downloadable"}
              onSelect={() => onChosen(model)}
              onDownload={() => onChosen(model)}
              showRecommended={false}
            />
          ))}
        </div>
      </details>
    </StepFrame>
  );
};
