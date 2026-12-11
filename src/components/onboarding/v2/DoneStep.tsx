import React from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../ui/Button";
import { StepFrame } from "./StepFrame";
import { useShortcutLabel } from "./useShortcutLabel";

export const DoneStep: React.FC<{ onFinish: () => void }> = ({ onFinish }) => {
  const { t } = useTranslation("onboarding");
  const { shortcut } = useShortcutLabel();
  return (
    <StepFrame
      position={5}
      title={t("done.title")}
      body={t("done.body")}
      actions={
        <Button size="lg" onClick={onFinish} autoFocus>
          {t("done.finish")}
        </Button>
      }
    >
      <div className="flex flex-col items-center gap-3">
        <kbd className="font-sans px-4 py-2 text-lg font-semibold rounded-lg border-2 border-logo-primary/40 bg-logo-primary/10 text-text">
          {shortcut}
        </kbd>
        <p className="text-sm text-text/50">{t("done.hint")}</p>
      </div>
    </StepFrame>
  );
};
