import React from "react";
import { useTranslation } from "react-i18next";
import DictusLogo from "../../icons/DictusLogo";

export const TOTAL_STEPS = 5;

interface StepFrameProps {
  /** 1-based position shown in the progress dots. */
  position: number;
  title: string;
  body?: string;
  children?: React.ReactNode;
  /** Buttons, right-aligned at the bottom. */
  actions: React.ReactNode;
}

export const StepFrame: React.FC<StepFrameProps> = ({
  position,
  title,
  body,
  children,
  actions,
}) => {
  const { t } = useTranslation("onboarding");
  return (
    <div className="h-full w-full flex flex-col items-center px-6 py-8 gap-6 overflow-y-auto">
      <div className="flex flex-col items-center gap-3 shrink-0">
        <DictusLogo width={140} />
        <div
          className="flex items-center gap-1.5"
          role="progressbar"
          aria-valuemin={1}
          aria-valuemax={TOTAL_STEPS}
          aria-valuenow={position}
          aria-label={t("progress", {
            current: position,
            total: TOTAL_STEPS,
          })}
        >
          {Array.from({ length: TOTAL_STEPS }, (_, i) => (
            <span
              key={i}
              className={`h-1.5 rounded-full transition-all duration-300 ${
                i + 1 === position
                  ? "w-6 bg-logo-primary"
                  : i + 1 < position
                    ? "w-1.5 bg-logo-primary/60"
                    : "w-1.5 bg-mid-gray/30"
              }`}
            />
          ))}
        </div>
      </div>

      <div className="w-full max-w-md flex-1 flex flex-col gap-5">
        <div className="text-center flex flex-col gap-2">
          <h1 className="text-xl font-semibold text-text">{title}</h1>
          {body && <p className="text-text/70">{body}</p>}
        </div>
        {children}
      </div>

      <div className="w-full max-w-md flex items-center justify-end gap-2 shrink-0">
        {actions}
      </div>
    </div>
  );
};
