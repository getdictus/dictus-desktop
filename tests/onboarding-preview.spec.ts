import { test, expect, type Page } from "@playwright/test";

const focusInDialog = (page: Page) =>
  page.evaluate(() => {
    const dialog = document.querySelector('[role="dialog"]');
    const active = document.activeElement;
    return !!dialog && !!active && active !== dialog && dialog.contains(active);
  });

const focusedName = (page: Page) =>
  page.evaluate(() => {
    const active = document.activeElement as HTMLElement | null;
    return active?.getAttribute("aria-label") ?? active?.textContent ?? "";
  });

const tabAround = async (page: Page, key: "Tab" | "Shift+Tab") => {
  for (let i = 0; i < 8; i++) {
    await page.keyboard.press(key);
    expect(await focusInDialog(page), `${key} press ${i + 1}`).toBe(true);
  }
};

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() =>
    localStorage.setItem("dictus.flags.onboardingV2", "1"),
  );
  await page.goto("/tests/harness/onboarding.html");
  await page.getByRole("button", { name: "Open" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
});

test("Tab and Shift+Tab stay inside the onboarding preview", async ({
  page,
}) => {
  const start = page.getByRole("button", { name: "Get started" });
  const close = page.getByRole("button", { name: "Close preview" });

  await page.keyboard.press("Shift+Tab");
  expect(await focusedName(page)).toBe("Close preview");

  await close.focus();
  await page.keyboard.press("Tab");
  await expect(start).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(close).toBeFocused();

  await tabAround(page, "Tab");
  await tabAround(page, "Shift+Tab");
});

test("focus stays inside the preview after it moves to the next step", async ({
  page,
}) => {
  await page.getByRole("button", { name: "Get started" }).click();
  const back = page.getByRole("button", { name: "Back" });
  const close = page.getByRole("button", { name: "Close preview" });
  await expect(back).toBeVisible();

  await page.keyboard.press("Tab");
  expect(await focusInDialog(page)).toBe(true);

  await close.focus();
  await page.keyboard.press("Tab");
  expect(await focusInDialog(page)).toBe(true);
  await page.keyboard.press("Shift+Tab");
  await expect(close).toBeFocused();

  await tabAround(page, "Tab");
  await tabAround(page, "Shift+Tab");

  await close.click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Open" })).toBeFocused();
});

test("the onboarding flag switch is named by its label", async ({ page }) => {
  await page.getByRole("button", { name: "Close preview" }).click();
  const flag = page.getByRole("checkbox", { name: "New onboarding (5 steps)" });
  await expect(flag).toBeChecked();
  // The input is visually hidden under the drawn track, as for a user.
  await flag.uncheck({ force: true });
  await expect(page.getByRole("button", { name: "Open" })).toHaveCount(0);
});

test("the main button is centred and keeps its width from one step to the next", async ({
  page,
}) => {
  await page.setViewportSize({ width: 680, height: 570 });
  const box = async (name: string) => {
    const b = await page.getByRole("button", { name }).boundingBox();
    expect(b, name).not.toBeNull();
    return b!;
  };
  const centreOffset = (b: { x: number; width: number }) =>
    Math.abs(b.x + b.width / 2 - 340);

  const start = await box("Get started");
  expect(centreOffset(start)).toBeLessThanOrEqual(1);

  await page.getByRole("button", { name: "Get started" }).click();
  const next = await box("Continue");
  const back = await box("Back");
  expect(centreOffset(next)).toBeLessThanOrEqual(1);
  expect(Math.abs(next.width - start.width)).toBeLessThanOrEqual(1);
  expect(centreOffset(back)).toBeLessThanOrEqual(1);
  expect(back.y).toBeGreaterThan(next.y + next.height);
});
