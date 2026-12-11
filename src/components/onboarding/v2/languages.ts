import { LANGUAGES } from "@/lib/constants/languages";

/** Dictation languages offered in onboarding: every language but "auto". */
export const DICTATION_LANGUAGES = LANGUAGES.filter((l) => l.value !== "auto");

/** The language's name in the UI language, e.g. "Français" for fr in French. */
export const languageName = (code: string, uiLanguage: string): string => {
  try {
    const name = new Intl.DisplayNames([uiLanguage], { type: "language" }).of(
      code,
    );
    if (name && name !== code) {
      return name.charAt(0).toLocaleUpperCase(uiLanguage) + name.slice(1);
    }
  } catch {
    // Unknown code or no Intl.DisplayNames: fall through to the English label.
  }
  return LANGUAGES.find((l) => l.value === code)?.label ?? code;
};

// Locale codes that name a dictation language under another code: Norwegian
// Bokmål is "nb" in system locales and "no" in the dictation list.
const LOCALE_ALIASES: Record<string, string> = { nb: "no" };

/** Maps a system locale such as "fr-FR" or "zh-TW" to a dictation language. */
export const dictationLanguageForLocale = (
  systemLocale: string | null | undefined,
): string => {
  if (!systemLocale) return "en";
  const normalized = systemLocale.replace("_", "-").toLowerCase();
  if (normalized.startsWith("zh")) {
    return /hant|tw|hk|mo/.test(normalized) ? "zh-Hant" : "zh-Hans";
  }
  const exact = DICTATION_LANGUAGES.find(
    (l) => l.value.toLowerCase() === normalized,
  );
  if (exact) return exact.value;
  const base = normalized.split("-")[0];
  const prefix = LOCALE_ALIASES[base] ?? base;
  return (
    DICTATION_LANGUAGES.find((l) => l.value.toLowerCase() === prefix)?.value ??
    "en"
  );
};
