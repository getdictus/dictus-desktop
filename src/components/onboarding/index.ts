import { restoreInterruptedTestDictation } from "./v2/testDictation";

export { OnboardingEntry as default } from "./entry";
export { AccessibilityOnboardingEntry as AccessibilityOnboarding } from "./entry";
export { default as ModelCard } from "./ModelCard";
export type { ModelCardStatus } from "./ModelCard";

// App imports this module at startup. If the guided try of the 5-step
// onboarding was interrupted, put the user's paste method back.
restoreInterruptedTestDictation();
