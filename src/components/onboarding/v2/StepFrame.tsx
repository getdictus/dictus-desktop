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
  /** The step's one main button. It takes the width of the action column. */
  action: React.ReactNode;
  /** A discreet line under the button: a BackLink, or a short status. */
  secondary?: React.ReactNode;
}

/**
 * Every step shares one layout: the logo and the progress dots stay at the
 * top, and the text, the step's control and its button form a single centred
 * column in the space below. The line under the button keeps its height when
 * empty, so the button sits at the same distance from the column's end on
 * every step.
 */
export const StepFrame: React.FC<StepFrameProps> = ({
  position,
  title,
  body,
  children,
  action,
  secondary,
}) => {
  const { t } = useTranslation("onboarding");
  return (
    <div className="h-full w-full flex flex-col items-center pt-8 pb-4">
      <div className="flex flex-col items-center gap-3 shrink-0">
        <DictusLogo width={120} />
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

      <div className="w-full flex-1 min-h-0 flex flex-col justify-center gap-8 py-6">
        {/* Full width, so a scrollbar sits at the window edge and the column stays centred. */}
        <div className="min-h-0 overflow-y-auto">
          <div className="mx-auto w-full max-w-lg px-6 py-1 flex flex-col gap-5">
            <div className="text-center flex flex-col gap-2">
              <h1 className="text-lg font-semibold text-text">{title}</h1>
              {body && <p className="text-text/70">{body}</p>}
            </div>
            {children}
          </div>
        </div>

        <div className="shrink-0 px-6 flex flex-col items-center gap-2">
          <div className="w-full max-w-xs flex flex-col *:w-full">{action}</div>
          <div className="min-h-6 flex items-center justify-center text-center">
            {secondary}
          </div>
        </div>
      </div>
    </div>
  );
};

/** The Back control of a step: a quiet text link under the main button. */
export const BackLink: React.FC<{ onClick: () => void }> = ({ onClick }) => {
  const { t } = useTranslation("onboarding");
  return (
    <button
      type="button"
      onClick={onClick}
      className="px-2 text-sm text-text/60 rounded hover:text-text hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-logo-primary cursor-pointer"
    >
      {t("back")}
    </button>
  );
};
