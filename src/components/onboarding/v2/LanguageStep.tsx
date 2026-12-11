import React, { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "../../ui/Button";
import { Dropdown } from "../../ui/Dropdown";
import { StepFrame } from "./StepFrame";
import { DICTATION_LANGUAGES, languageName } from "./languages";

interface LanguageStepProps {
  language: string;
  onChange: (language: string) => void;
  onBack: () => void;
  onNext: () => void;
}

export const LanguageStep: React.FC<LanguageStepProps> = ({
  language,
  onChange,
  onBack,
  onNext,
}) => {
  const { t, i18n } = useTranslation("onboarding");
  const options = useMemo(
    () =>
      DICTATION_LANGUAGES.map((l) => ({
        value: l.value,
        label: languageName(l.value, i18n.language),
      })).sort((a, b) => a.label.localeCompare(b.label, i18n.language)),
    [i18n.language],
  );

  return (
    <StepFrame
      position={2}
      title={t("language.title")}
      body={t("language.body")}
      actions={
        <>
          <Button variant="ghost" size="lg" onClick={onBack}>
            {t("back")}
          </Button>
          <Button size="lg" onClick={onNext}>
            {t("continue")}
          </Button>
        </>
      }
    >
      <Dropdown
        className="w-full"
        options={options}
        selectedValue={language}
        onSelect={onChange}
      />
    </StepFrame>
  );
};
