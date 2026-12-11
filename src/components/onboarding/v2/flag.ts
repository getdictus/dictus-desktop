// Feature flag for the 5-step onboarding (#118). Off by default.
//
// The flag lives in the webview's localStorage so it can be flipped from
// Settings → Debug without a terminal and without a new persisted setting.
// A build can also force it on with VITE_DICTUS_ONBOARDING_V2=1, which is how a
// fresh-data dev run reaches the new flow before any settings screen exists.

const STORAGE_KEY = "dictus.flags.onboardingV2";

export const isOnboardingV2Enabled = (): boolean => {
  if (import.meta.env.VITE_DICTUS_ONBOARDING_V2 === "1") return true;
  try {
    return localStorage.getItem(STORAGE_KEY) === "1";
  } catch {
    return false;
  }
};

export const setOnboardingV2Enabled = (enabled: boolean): void => {
  try {
    if (enabled) {
      localStorage.setItem(STORAGE_KEY, "1");
    } else {
      localStorage.removeItem(STORAGE_KEY);
    }
  } catch (e) {
    console.warn("Failed to store the onboarding flag:", e);
  }
};
