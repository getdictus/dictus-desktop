import React from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../ui/Button";
import { StepFrame } from "./StepFrame";

export const WelcomeStep: React.FC<{ onNext: () => void }> = ({ onNext }) => {
  const { t } = useTranslation("onboarding");
  return (
    <StepFrame
      position={1}
      title={t("welcome.title")}
      body={t("welcome.body")}
      actions={
        <Button size="lg" onClick={onNext} autoFocus>
          {t("welcome.start")}
        </Button>
      }
    />
  );
};
