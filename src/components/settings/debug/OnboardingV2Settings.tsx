import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { X } from "lucide-react";
import {
  isOnboardingV2Enabled,
  setOnboardingV2Enabled,
} from "../../onboarding/v2/flag";
import { OnboardingFlow } from "../../onboarding/v2/OnboardingFlow";
import { Button } from "../../ui/Button";
import { SettingContainer } from "../../ui/SettingContainer";
import { ToggleSwitch } from "../../ui/ToggleSwitch";

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * The flag of the 5-step onboarding (#118), and a way to walk through it now:
 * the flag alone only matters on a first launch, which a tester with an
 * existing install never sees again.
 */
export const OnboardingV2Settings: React.FC = () => {
  const { t } = useTranslation("onboarding");
  const [enabled, setEnabled] = useState(isOnboardingV2Enabled);
  const [previewing, setPreviewing] = useState(false);
  const openButton = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDivElement>(null);

  // The preview is modal: the settings under it leave the tab order and the
  // accessibility tree, Tab and Shift+Tab wrap around inside it, and focus
  // goes back to Open when it closes.
  useEffect(() => {
    if (!previewing) return;
    const root = document.getElementById("root");
    root?.setAttribute("inert", "");
    root?.setAttribute("aria-hidden", "true");
    dialog.current?.focus();
    const wrapTab = (e: KeyboardEvent) => {
      const box = dialog.current;
      if (e.key !== "Tab" || !box) return;
      // Read on each press: the controls change with every onboarding step.
      const controls = Array.from(
        box.querySelectorAll<HTMLElement>(FOCUSABLE),
      ).filter((el) => el.getClientRects().length > 0);
      const first = controls[0];
      const last = controls[controls.length - 1];
      const active = document.activeElement;
      const outside = active === box || !box.contains(active);
      if (!first) {
        e.preventDefault();
      } else if (e.shiftKey && (outside || active === first)) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (outside || active === last)) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", wrapTab);
    return () => {
      document.removeEventListener("keydown", wrapTab);
      root?.removeAttribute("inert");
      root?.removeAttribute("aria-hidden");
      openButton.current?.querySelector("button")?.focus();
    };
  }, [previewing]);

  return (
    <>
      <ToggleSwitch
        checked={enabled}
        onChange={(next) => {
          setOnboardingV2Enabled(next);
          setEnabled(isOnboardingV2Enabled());
        }}
        label={t("debug.flag.label")}
        description={t("debug.flag.description")}
        descriptionMode="tooltip"
        grouped={true}
      />
      {enabled && (
        <SettingContainer
          title={t("debug.preview.label")}
          description={t("debug.preview.description")}
          descriptionMode="tooltip"
          grouped={true}
        >
          <div ref={openButton}>
            <Button variant="secondary" onClick={() => setPreviewing(true)}>
              {t("debug.preview.open")}
            </Button>
          </div>
        </SettingContainer>
      )}
      {previewing &&
        createPortal(
          <div
            ref={dialog}
            role="dialog"
            aria-modal="true"
            aria-label={t("debug.preview.label")}
            tabIndex={-1}
            className="fixed inset-0 z-[100] bg-background outline-none"
          >
            <OnboardingFlow onFinish={() => setPreviewing(false)} />
            <button
              type="button"
              onClick={() => setPreviewing(false)}
              aria-label={t("debug.preview.close")}
              title={t("debug.preview.close")}
              className="absolute top-3 end-3 p-2 rounded-lg text-text/50 hover:text-text hover:bg-mid-gray/10"
            >
              <X className="w-5 h-5" />
            </button>
          </div>,
          document.body,
        )}
    </>
  );
};
