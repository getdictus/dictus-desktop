import React from "react";
import { useTranslation } from "react-i18next";
import { ToggleSwitch } from "../../ui/ToggleSwitch";
import { useSettings } from "../../../hooks/useSettings";

interface CohereNanoTrialToggleProps {
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
}

export const CohereNanoTrialToggle: React.FC<CohereNanoTrialToggleProps> = ({
  descriptionMode = "tooltip",
  grouped = false,
}) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();

  return (
    <ToggleSwitch
      checked={getSetting("cohere_nano_trial") ?? false}
      onChange={(enabled) => updateSetting("cohere_nano_trial", enabled)}
      isUpdating={isUpdating("cohere_nano_trial")}
      label={t("settings.debug.cohereNanoTrial.label")}
      description={t("settings.debug.cohereNanoTrial.description")}
      descriptionMode={descriptionMode}
      grouped={grouped}
    />
  );
};
