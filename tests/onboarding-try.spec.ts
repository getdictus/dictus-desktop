import { test, expect, type Page } from "@playwright/test";

const BACKUP_KEY = "dictus.onboarding.pasteMethodBackup";

declare global {
  interface Window {
    __ipc: { cmd: string; args: Record<string, unknown> }[];
    __ipcOverrides?: Record<string, () => unknown>;
    __releaseInit: () => void;
  }
}

const pasteMethodWrites = (page: Page) =>
  page.evaluate(() =>
    window.__ipc
      .filter((c) => c.cmd === "change_paste_method_setting")
      .map((c) => c.args.method),
  );

const backup = (page: Page) =>
  page.evaluate((key) => localStorage.getItem(key), BACKUP_KEY);

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    const gate = new Promise<void>((resolve) => {
      window.__releaseInit = resolve;
    });
    window.__ipcOverrides = {
      initialize_enigo: () => gate,
      initialize_shortcuts: () => gate,
    };
  });
  await page.goto("/tests/harness/onboarding.html?view=try");
  await expect(page.getByRole("button", { name: "Skip" })).toBeVisible();
});

test("leaving the try during input setup leaves the paste method alone", async ({
  page,
}) => {
  await page.getByRole("button", { name: "unmount" }).click();
  await expect(page.getByRole("button", { name: "Skip" })).toHaveCount(0);

  await page.evaluate(() => window.__releaseInit());
  await page.waitForTimeout(1_500);

  expect(await pasteMethodWrites(page)).toEqual([]);
  expect(await backup(page)).toBeNull();
});

test("leaving the try after it switched paste off restores the paste method", async ({
  page,
}) => {
  await page.evaluate(() => window.__releaseInit());
  await expect.poll(() => pasteMethodWrites(page)).toEqual(["none"]);

  await page.getByRole("button", { name: "unmount" }).click();

  await expect
    .poll(() => pasteMethodWrites(page), { timeout: 5_000 })
    .toEqual(["none", "ctrl_v"]);
  await expect.poll(() => backup(page), { timeout: 5_000 }).toBeNull();
});
