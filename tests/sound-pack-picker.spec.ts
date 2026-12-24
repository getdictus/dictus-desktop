import { test, expect, type Page } from "@playwright/test";

const open = async (page: Page, query = "", selected = "Wood") => {
  await page.goto(`/tests/harness/sound-pack-picker.html${query}`);
  await expect(radio(page, selected)).toBeChecked();
};

const radio = (page: Page, name: string) =>
  page.getByRole("radio", { name, exact: true });

const preview = (page: Page, name: string) =>
  page.getByRole("button", { name: `Preview ${name}`, exact: true });

/** The theme of every `cmd` call the page sent to the backend, in order. */
const themesSent = (page: Page, cmd: string) =>
  page.evaluate(
    (name) =>
      window.__ipc
        .filter((call) => call.cmd === name)
        .map((call) => call.args.theme),
    cmd,
  );

const savedPacks = (page: Page) =>
  themesSent(page, "change_sound_theme_setting");

const expectChosen = async (page: Page, name: string) => {
  await expect(radio(page, name)).toBeFocused();
  await expect(radio(page, name)).toBeChecked();
  await expect(page.getByRole("radio", { checked: true })).toHaveCount(1);
};

test.describe("sound pack picker", () => {
  test("arrow keys choose the next or previous pack and wrap around", async ({
    page,
  }) => {
    await open(page);
    await radio(page, "Wood").focus();

    const steps = [
      ["ArrowRight", "Synth"],
      ["ArrowDown", "Minimal"],
      ["ArrowRight", "Wood"],
      ["ArrowLeft", "Minimal"],
      ["ArrowUp", "Synth"],
    ];
    for (const [key, pack] of steps) {
      await page.keyboard.press(key);
      await expectChosen(page, pack);
    }

    expect(await savedPacks(page)).toEqual([
      "synthe",
      "minimal",
      "bois",
      "minimal",
      "synthe",
    ]);
  });

  test("Tab stops on the chosen pack, then its preview, then leaves", async ({
    page,
  }) => {
    await open(page, "?pack=synthe", "Synth");
    await page.getByRole("button", { name: "More information" }).focus();

    await page.keyboard.press("Tab");
    await expect(radio(page, "Synth")).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(preview(page, "Synth")).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(page.getByRole("button", { name: "after" })).toBeFocused();

    await page.keyboard.press("Shift+Tab");
    await expect(preview(page, "Synth")).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await expect(radio(page, "Synth")).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await expect(
      page.getByRole("button", { name: "More information" }),
    ).toBeFocused();

    expect(await savedPacks(page)).toEqual([]);
  });

  test("the preview button of the pack reached plays that pack", async ({
    page,
  }) => {
    await open(page);
    await radio(page, "Wood").focus();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("Tab");
    await expect(preview(page, "Synth")).toBeFocused();
    await page.keyboard.press("Enter");

    expect(await themesSent(page, "preview_sound_pack")).toEqual(["synthe"]);
    expect(await savedPacks(page)).toEqual(["synthe"]);
  });

  test("the group has a name and the focused pack a visible ring", async ({
    page,
  }) => {
    await open(page);
    await expect(
      page.getByRole("radiogroup", { name: "Sound Pack" }),
    ).toBeVisible();

    await radio(page, "Wood").focus();
    await page.keyboard.press("ArrowRight");
    await expectChosen(page, "Synth");
    await expect(radio(page, "Synth")).not.toHaveCSS("outline-style", "none");
  });

  test("the last pack reached by fast arrows is the one saved", async ({
    page,
  }) => {
    await open(page);
    await radio(page, "Wood").focus();
    // All dispatched in one task: no time to wait for the backend in between.
    await page.evaluate(() => {
      for (let i = 0; i < 8; i++) {
        document.activeElement?.dispatchEvent(
          new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }),
        );
      }
    });

    await expectChosen(page, "Minimal");
    const saved = await savedPacks(page);
    expect(saved).toHaveLength(8);
    expect(saved.at(-1)).toBe("minimal");
  });

  test("a pack outside the list is a Tab stop until another is chosen", async ({
    page,
  }) => {
    await open(page, "?pack=marimba", "Marimba");
    await page.getByRole("button", { name: "More information" }).focus();
    await page.keyboard.press("Tab");
    await expect(radio(page, "Marimba")).toBeFocused();

    await page.keyboard.press("ArrowRight");
    await expectChosen(page, "Wood");
    await expect(radio(page, "Marimba")).toHaveCount(0);

    await page.keyboard.press("ArrowLeft");
    await expectChosen(page, "Minimal");
  });

  test("a disabled picker is skipped by Tab", async ({ page }) => {
    await open(page, "?disabled");
    await expect(radio(page, "Wood")).toBeDisabled();
    await expect(preview(page, "Wood")).toBeDisabled();

    await page.getByRole("button", { name: "More information" }).focus();
    await page.keyboard.press("Tab");
    await expect(page.getByRole("button", { name: "after" })).toBeFocused();
  });

  test("the mouse still chooses and previews any pack", async ({ page }) => {
    await open(page);
    await preview(page, "Minimal").click();
    expect(await themesSent(page, "preview_sound_pack")).toEqual(["minimal"]);
    expect(await savedPacks(page)).toEqual([]);
    await expect(radio(page, "Wood")).toBeChecked();

    await radio(page, "Synth").click();
    await expect(radio(page, "Synth")).toBeChecked();
    expect(await savedPacks(page)).toEqual(["synthe"]);
  });
});
