// Creating tax cases from the overview.
//
// The test database outlives a run, so every label is unique and tests
// never expect an empty list.

import { expect, expectNoAxeViolations, test } from "./fixtures";

function uniqueLabel(prefix: string): string {
  return `${prefix} ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
}

test.describe("without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("a new case is listed and survives a reload", async ({ page }) => {
    const label = uniqueLabel("Beispielfall");
    await page.goto("/");
    await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
    await page.getByRole("button", { name: "Steuerfall anlegen" }).click();

    await expect(page).toHaveURL("/");
    const list = page.locator(".case-list");
    await expect(list.getByText(label, { exact: true })).toBeVisible();
    await expect(page.getByRole("textbox", { name: "Bezeichnung" })).toHaveValue("");

    await page.reload();
    await expect(list.getByText(label, { exact: true })).toHaveCount(1);
  });
});

for (const scheme of ["light", "dark"] as const) {
  test(`a missing label is explained next to the field (${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto("/");
    await page.getByRole("button", { name: "Steuerfall anlegen" }).click();

    await expect(page).toHaveTitle(/^Fehler: /);
    const summary = page.locator(".error-summary");
    await expect(summary).toBeFocused();
    await expect(summary.getByRole("heading")).toHaveText("Steuerfall nicht angelegt");

    await expectNoAxeViolations(page);

    // Not getByLabel: after axe it crashes the page in Playwright's Firefox.
    const field = page.getByRole("textbox", { name: "Bezeichnung" });
    await expect(field).toHaveAttribute("aria-invalid", "true");
    await expect(field).toHaveAccessibleDescription(/Bezeichnung eingeben/);

    // The summary links to the field.
    await expect(summary.getByRole("link")).toHaveAttribute("href", "#label");
  });
}

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  test("the form and its error reflow without horizontal scrolling", async ({ page }) => {
    await page.goto("/");
    await page.getByRole("textbox", { name: "Bezeichnung" }).fill("x".repeat(101));
    await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
    await expect(page.locator(".error-summary")).toBeVisible();
    const width = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(width).toBeLessThanOrEqual(320);
  });
});
