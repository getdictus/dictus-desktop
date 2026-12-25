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
  // user's paste method back when the step goes away. If pasting cannot be
  // switched off, every global shortcut stays off for the step: a dictation
  // must never land in another app.
  useEffect(() => {
    let cancelled = false;
    let suspended: Promise<boolean> = Promise.resolve(false);
    // Both are idempotent: the permission step or a returning session may
    // already have run them. They run first, so nothing registers a shortcut
    // after the suspension below.
    Promise.all([commands.initializeEnigo(), commands.initializeShortcuts()])
      .catch((e) => console.warn("Failed to initialize input:", e))
      .then(async () => {
        // Left during the setup: the cleanup below already ran, and nothing
        // would restore the paste method after a begin queued now.
        if (cancelled) return;
        await beginTestDictation();
        if (!cancelled) setState("ready");
      })
      .catch((e) => {
        console.error("Failed to prepare the test dictation:", e);
        if (cancelled) return;
        suspended = commands
          .suspendAllShortcuts()
          .then((r) => r.status === "ok")
          .catch(() => false);
        setState("error");
      });
    return () => {
      cancelled = true;
      void suspended
        .then(async (s) => {
          if (s) await commands.resumeAllShortcuts();
        })
        .catch((e) => console.warn("Failed to resume shortcuts:", e));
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
        state === "error"
          ? t("try.error")
          : pushToTalk
            ? t("try.pushToTalk", { shortcut })
            : t("try.toggle", { shortcut })
      }
      action={
        text ? (
          <Button size="lg" onClick={onNext} autoFocus>
            {t("continue")}
          </Button>
        ) : (
          <Button variant="secondary" size="lg" onClick={onNext}>
            {t("try.skip")}
          </Button>
        )
      }
    >
      {state !== "error" && (
        <>
          <div
            aria-live="polite"
            className={`min-h-32 w-full rounded-lg border-2 p-4 flex items-center justify-center text-center transition-colors select-text ${
              text
                ? "border-emerald-500/50 bg-emerald-500/5 text-text"
                : "border-dashed border-mid-gray/30 text-text/40"
            }`}
          >
            {state === "arming" ? (
              <Loader2 className="w-5 h-5 animate-spin" />
            ) : (
              text || t("try.placeholder")
            )}
          </div>
          {text ? (
            <div className="flex items-center justify-center gap-2 text-emerald-400 text-sm">
              <Check className="w-4 h-4" />
              {t("try.success")}
            </div>
          ) : (
            <div className="flex items-center justify-center gap-2 text-text/50 text-xs">
              <ShieldCheck className="w-4 h-4 shrink-0" />
              {t("try.safeNote")}
            </div>
          )}
        </>
      )}
    </StepFrame>
  );
};
