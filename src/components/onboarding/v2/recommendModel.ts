import type { ModelInfo } from "@/bindings";

// Models above this size are never recommended on first run: a new user should
// be dictating in minutes, not waiting for a 1.5 GB download.
const MAX_RECOMMENDED_SIZE_MB = 1100;

const supports = (model: ModelInfo, language: string): boolean =>
  model.supported_languages.includes(language) ||
  model.supported_languages.includes(language.split("-")[0]);

/**
 * Picks the one model the onboarding offers for a dictation language.
 *
 * The catalog's own recommended model wins whenever it covers the language.
 * Otherwise the best speed + accuracy trade-off among the models that cover it
 * and stay under the size cap, the smaller one on a tie.
 */
export const recommendModel = (
  models: ModelInfo[],
  language: string,
): ModelInfo | undefined => {
  const candidates = models.filter(
    (m) => !m.is_custom && supports(m, language),
  );

  const catalogPick = candidates.find((m) => m.is_recommended);
  if (catalogPick) return catalogPick;

  const score = (m: ModelInfo) => m.accuracy_score + m.speed_score;
  const ranked = [...candidates].sort(
    (a, b) => score(b) - score(a) || a.size_mb - b.size_mb,
  );
  return (
    ranked.find((m) => m.size_mb <= MAX_RECOMMENDED_SIZE_MB) ??
    ranked[0] ??
    models.find((m) => m.is_recommended)
  );
};
