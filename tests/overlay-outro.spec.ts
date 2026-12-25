import { test, expect, type Page } from "@playwright/test";

// The end of a Smart Mode dictation plays a 700 ms outro before the overlay
// fades (OUTRO_TOTAL_MS), and the CSS fade takes 300 ms more.
const AFTER_OUTRO_MS = 1200;

// The centre of the cancel circle in the 400 x 84 overlay window.
const CIRCLE = { x: 350, y: 42 };

type Step = [atMs: number, event: string, state?: string];

/** Opens the overlay in the processing state, fully visible. */
async function openProcessing(page: Page) {
  await page.setViewportSize({ width: 400, height: 84 });
  await page.goto("/tests/harness/overlay-outro.html");
  await page.waitForFunction(() => typeof window.__emit === "function");
  // The listeners are registered after the first render: send the event again
  // until it is heard.
  await expect
    .poll(async () => {
      await page.evaluate(() => window.__emit("show-overlay", "processing"));
      return page.locator(".overlay-shell.fade-in .cancel-pill").count();
    })
    .toBe(1);
  await expect(page.locator(".overlay-shell")).toHaveCSS("opacity", "1");
}

/**
 * Sends the steps at their time after the first one, then samples the opacity
 * of the pill and the circle on every frame until `untilMs`.
 */
const play = (page: Page, steps: Step[], untilMs: number) =>
  page.evaluate(
    async ({ steps, untilMs }) => {
      const opacity = (selector: string) => {
        let value = 1;
        let el = document.querySelector(selector);
        if (!el) return 0;
        for (; el; el = el.parentElement) {
          value *= Number(getComputedStyle(el).opacity);
        }
        return value;
      };
      const frames: { ms: number; pill: number; circle: number }[] = [];
      const start = performance.now();
      const pending = [...steps];
      for (;;) {
        const ms = performance.now() - start;
        while (pending.length > 0 && pending[0][0] <= ms) {
          const [, event, state] = pending.shift()!;
          void window.__emit(event, state);
        }
        frames.push({
          ms,
          pill: opacity(".recording-overlay"),
          circle: opacity(".cancel-pill"),
        });
        if (ms >= untilMs) return frames;
        await new Promise(requestAnimationFrame);
      }
    },
    { steps, untilMs },
  );

test("a dictation started during the outro keeps its overlay", async ({
  page,
}) => {
  await openProcessing(page);
  const frames = await play(
    page,
    [
      [0, "hide-overlay"],
      [300, "show-overlay", "recording"],
    ],
    AFTER_OUTRO_MS,
  );

  await page.mouse.click(CIRCLE.x, CIRCLE.y);
  const last = frames[frames.length - 1];
  const cancels = await page.evaluate(() => window.__cancels);
  expect({ pill: last.pill, circle: last.circle, cancels }).toEqual({
    pill: 1,
    circle: 1,
    cancels: 1,
  });
});

test("a hide right after that new dictation is not ignored", async ({
  page,
}) => {
  await openProcessing(page);
  // The hide arrives while show-overlay still waits for the settings.
  await page.evaluate(() => (window.__settingsDelayMs = 100));
  const frames = await play(
    page,
    [
      [0, "hide-overlay"],
      [300, "show-overlay", "recording"],
      [350, "hide-overlay"],
    ],
    350 + AFTER_OUTRO_MS,
  );

  expect(frames[frames.length - 1]).toMatchObject({ pill: 0, circle: 0 });
});

test("without a new dictation the pill and the circle leave together", async ({
  page,
}) => {
  await openProcessing(page);
  const frames = await play(page, [[0, "hide-overlay"]], AFTER_OUTRO_MS);

  // Still up during the outro, gone after it, equal on every frame.
  for (const { pill } of frames.filter(({ ms }) => ms < 650)) {
    expect(pill).toBe(1);
  }
  for (const { pill, circle } of frames) expect(circle).toBe(pill);
  expect(frames[frames.length - 1].pill).toBe(0);

  // The faded circle takes no clicks.
  await page.mouse.click(CIRCLE.x, CIRCLE.y);
  expect(await page.evaluate(() => window.__cancels)).toBe(0);
});
