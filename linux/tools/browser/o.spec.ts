import { test, expect } from "@playwright/test";
test.use({ launchOptions: { executablePath: "/home/pierre/.cache/ms-playwright/chromium_headless_shell-1259/chrome-headless-shell-linux64/chrome-headless-shell" } });
for (const state of ["transcribing", "processing"]) test(state, async ({ page }) => {
  await page.setViewportSize({ width: 400, height: 84 });
  await page.goto("/tests/tmp140/o.html");
  await page.waitForFunction(() => (window as any).__emit);
  await expect.poll(async () => { await page.evaluate((s) => (window as any).__emit("show-overlay", s), state); return page.locator(".overlay-shell.fade-in .cancel-pill").count(); }).toBe(1);
  await page.waitForTimeout(600);
  await page.mouse.click(350, 42);
  const visible = await page.evaluate(() => (window as any).cancels);
  const r = await page.evaluate(async () => {
    const eff = (sel: string) => { let o = 1; for (let e: Element | null = document.querySelector(sel); e; e = e.parentElement) o *= +getComputedStyle(e).opacity; return o; };
    const rows: number[][] = []; const t0 = performance.now(); (window as any).__emit("hide-overlay");
    while (performance.now() - t0 < 1100) { await new Promise(requestAnimationFrame); rows.push([performance.now() - t0, eff(".recording-overlay"), eff(".cancel-pill")]); }
    const f = (k: number) => [rows.find((x) => x[k] < 0.95)?.[0], rows.find((x) => x[k] < 0.05)?.[0]].map((x) => Math.round(x ?? -1));
    return { pill: f(1), circle: f(2), maxDiff: Math.max(...rows.map((x) => Math.abs(x[1] - x[2]))) };
  });
  await page.mouse.click(350, 42);
  const hidden = await page.evaluate(() => (window as any).cancels);
  expect(r.pill[1]).toBeGreaterThan(100); expect(r.circle).toEqual(r.pill); expect([visible, hidden]).toEqual([1, 1]);
  console.log(state, JSON.stringify(r), "cancels: visible click", visible, "after a click on the hidden circle", hidden);
});
