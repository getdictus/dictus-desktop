import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Check, Loader2, ShieldCheck } from "lucide-react";
import { commands, events } from "@/bindings";
import { Button } from "../../ui/Button";
import { StepFrame } from "./StepFrame";
import { beginTestDictation, endTestDictation } from "./testDictation";
import { useShortcutLabel } from "./useShortcutLabel";

type TryState = "arming" | "ready" | "error";

export const TryStep: React.FC<{ onNext: () => void }> = ({ onNext }) => {
  const { t } = useTranslation("onboarding");
  const { shortcut, pushToTalk } = useShortcutLabel();
  const [state, setState] = useState<TryState>("arming");
  const [text, setText] = useState("");

  // Arm the real global shortcut with pasting switched off, and put the
  // user's paste method back when the step goes away.
  useEffect(() => {
    let cancelled = false;
    // Both are idempotent: the permission step or a returning session may
    // already have run them.
    const input = Promise.all([
      commands.initializeEnigo(),
      commands.initializeShortcuts(),
    ]).catch((e) => console.warn("Failed to initialize input:", e));
    Promise.all([beginTestDictation(), input])
      .then(() => !cancelled && setState("ready"))
      .catch((e) => {
        console.error("Failed to prepare the test dictation:", e);
        if (!cancelled) setState("error");
      });
    return () => {
      cancelled = true;
      endTestDictation().catch((e) =>
        console.warn("Failed to restore the paste method:", e),
      );
    };
  }, []);

  useEffect(() => {
    const unlisten = events.historyUpdatePayload.listen((event) => {
      if (event.payload.action === "added") {
        const words = event.payload.entry.transcription_text.trim();
        if (words) setText((prev) => (prev ? `${prev} ${words}` : words));
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  return (
    <StepFrame
      position={5}
      title={t("try.title")}
      body={
        pushToTalk
          ? t("try.pushToTalk", { shortcut })
          : t("try.toggle", { shortcut })
      }
      actions={
        text ? (
          <Button size="lg" onClick={onNext} autoFocus>
            {t("continue")}
          </Button>
        ) : (
          <Button variant="ghost" size="lg" onClick={onNext}>
            {t("try.skip")}
          </Button>
        )
      }
    >
      <div
        aria-live="polite"
        className={`min-h-32 w-full rounded-lg border-2 p-4 text-start transition-colors select-text ${
          text
            ? "border-emerald-500/50 bg-emerald-500/5 text-text"
            : "border-dashed border-mid-gray/30 text-text/40"
        }`}
      >
        {state === "arming" ? (
          <Loader2 className="w-5 h-5 animate-spin" />
        ) : state === "error" ? (
          <span className="text-red-400">{t("try.error")}</span>
        ) : (
          text || t("try.placeholder")
        )}
      </div>
      {text ? (
        <div className="flex items-center gap-2 text-emerald-400 text-sm">
          <Check className="w-4 h-4" />
          {t("try.success")}
        </div>
      ) : (
        <div className="flex items-center gap-2 text-text/50 text-xs">
          <ShieldCheck className="w-4 h-4 shrink-0" />
          {t("try.safeNote")}
        </div>
      )}
    </StepFrame>
  );
};
