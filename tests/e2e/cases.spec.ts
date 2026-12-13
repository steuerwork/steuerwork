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

  test("a new case opens, is listed and survives a reload", async ({ page }) => {
    const label = uniqueLabel("Beispielfall");
    await page.goto("/");
    await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
    await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
    await page.getByRole("button", { name: "Steuerfall anlegen" }).click();

    // The new case's overview opens and says it was created.
    await expect(page).toHaveURL(/\/cases\/[0-9a-f-]+\?created=1$/);
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
    await expect(page.getByRole("status")).toContainText("Steuerfall angelegt");
    await expect(page.getByRole("link", { name: "Steuerinterview beginnen" })).toBeVisible();

    await page.getByRole("link", { name: "Alle Steuerfälle" }).click();
    const entry = page.locator(".case-list li", { hasText: label });
    await expect(entry).toContainText("Steuerjahr 2026");
    await expect(entry).toContainText("0 von 3 Schritten erledigt");
    await expect(entry.getByRole("link", { name: "Steuerinterview beginnen" })).toBeVisible();
    await expect(page.getByRole("textbox", { name: "Bezeichnung" })).toHaveValue("");
    await expect(page.getByRole("textbox", { name: "Steuerjahr" })).toHaveValue("2026");

    await page.reload();
    await expect(entry).toHaveCount(1);
  });
});

for (const scheme of ["light", "dark"] as const) {
  test(`a missing label and year are explained next to their fields (${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto("/");
    // The year comes filled in; empty it to see both errors.
    await page.getByRole("textbox", { name: "Steuerjahr" }).fill("");
    await page.getByRole("button", { name: "Steuerfall anlegen" }).click();

    await expect(page).toHaveTitle(/^Fehler: /);
    const summary = page.locator(".error-summary");
    await expect(summary).toBeFocused();
    await expect(summary.getByRole("heading")).toHaveText("Steuerfall nicht angelegt");
    await expect(summary.getByRole("link")).toHaveCount(2);

    await expectNoAxeViolations(page);

    // Not getByLabel: after axe it crashes the page in Playwright's Firefox.
    const field = page.getByRole("textbox", { name: "Bezeichnung" });
    await expect(field).toHaveAttribute("aria-invalid", "true");
    await expect(field).toHaveAccessibleDescription(/Bezeichnung eingeben/);

    const year = page.getByRole("textbox", { name: "Steuerjahr" });
    await expect(year).toHaveAttribute("aria-invalid", "true");
    await expect(year).toHaveAccessibleDescription(/Steuerjahr eingeben/);

    // The summary links to the fields.
    await expect(summary.getByRole("link").first()).toHaveAttribute("href", "#label");
    await expect(summary.getByRole("link").last()).toHaveAttribute("href", "#year");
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
