import { test, expect } from "@playwright/test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const LOCALES_DIR = join(process.cwd(), "src", "i18n", "locales");

const titles = (locale: string) => {
  const { errors } = JSON.parse(
    readFileSync(join(LOCALES_DIR, locale, "translation.json"), "utf8"),
  );
  return {
    "no-audio-captured": errors.noAudioCapturedTitle as string,
    "no-speech-detected": errors.noSpeechDetectedTitle as string,
  };
};

const locales = readdirSync(LOCALES_DIR).sort();

test("all 20 locales are checked", () => {
  expect(locales).toHaveLength(20);
});

for (const locale of locales) {
  test(`empty-capture messages fit in the pill (${locale})`, async ({
    page,
  }) => {
    // The overlay window is 400 x 84 (OVERLAY_WIDTH, OVERLAY_HEIGHT).
    await page.setViewportSize({ width: 400, height: 84 });
    await page.goto(`/tests/harness/overlay.html?lang=${locale}`);
    await page.waitForFunction(() => typeof window.__emit === "function");

    for (const [state, text] of Object.entries(titles(locale))) {
      // The overlay registers its listeners after its first render: send the
      // event again until it is heard.
      await expect
        .poll(
          async () => {
            await page.evaluate((s) => window.__emit("show-overlay", s), state);
            return page.evaluate(
              () =>
                document.querySelector(".overlay-error-text")?.textContent ??
                null,
            );
          },
          { message: state },
        )
        .toBe(text);

      const fits = await page.evaluate(() => {
        const pill = document.querySelector(".recording-overlay")!;
        const box = pill.getBoundingClientRect();
        const msg = document
          .querySelector(".overlay-error-text")!
          .getBoundingClientRect();
        return (
          pill.scrollWidth <= pill.clientWidth &&
          pill.scrollHeight <= pill.clientHeight &&
          msg.left >= box.left &&
          msg.right <= box.right &&
          msg.top >= box.top &&
          msg.bottom <= box.bottom
        );
      });
      expect(fits, `${state} fits in the pill`).toBe(true);
    }
  });
}
