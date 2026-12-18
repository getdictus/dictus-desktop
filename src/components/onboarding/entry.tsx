import React, { useEffect, useState } from "react";
import { commands } from "@/bindings";
import AccessibilityOnboarding from "./AccessibilityOnboarding";
import Onboarding from "./Onboarding";
import { isOnboardingV2Enabled } from "./v2/flag";
import { OnboardingFlow } from "./v2/OnboardingFlow";

// App.tsx renders the permission screen first, then the model screen, and only
// knows those two. These entries keep that contract and decide which flow runs:
// with the flag off they are the legacy screens, untouched; with it on, a new
// user gets the 5-step flow in place of the first screen, and the model screen
// passes straight through because the flow already set a model up.

interface AccessibilityEntryProps {
  onComplete: () => void;
}

const useHasModels = (
  check: () => ReturnType<typeof commands.hasAnyModelsAvailable>,
) => {
  const [hasModels, setHasModels] = useState<boolean | null>(null);
  useEffect(() => {
    check()
      .then((r) => setHasModels(r.status === "ok" && r.data))
      .catch(() => setHasModels(false));
  }, [check]);
  return hasModels;
};

const FlowOrPermissions: React.FC<AccessibilityEntryProps> = ({
  onComplete,
}) => {
  // A user with a model is a returning user whom App sends here only to
  // re-grant permissions: they keep the legacy permission screen.
  const hasModels = useHasModels(commands.hasAnyModelsAvailable);
  if (hasModels === null) return null;
  if (hasModels) return <AccessibilityOnboarding onComplete={onComplete} />;
  return <OnboardingFlow onFinish={onComplete} />;
};

export const AccessibilityOnboardingEntry: React.FC<AccessibilityEntryProps> = (
  props,
) =>
  isOnboardingV2Enabled() ? (
    <FlowOrPermissions {...props} />
  ) : (
    <AccessibilityOnboarding {...props} />
  );

interface ModelEntryProps {
  onModelSelected: () => void;
}

const PassThroughModelScreen: React.FC<ModelEntryProps> = ({
  onModelSelected,
}) => {
  const hasModels = useHasModels(commands.hasAnyModelsOrDownloads);
  useEffect(() => {
    if (hasModels) onModelSelected();
  }, [hasModels, onModelSelected]);
  // Fallback only: the flow cannot finish without a model.
  return hasModels === false ? (
    <Onboarding onModelSelected={onModelSelected} />
  ) : null;
};

export const OnboardingEntry: React.FC<ModelEntryProps> = (props) =>
  isOnboardingV2Enabled() ? (
    <PassThroughModelScreen {...props} />
  ) : (
    <Onboarding {...props} />
  );
