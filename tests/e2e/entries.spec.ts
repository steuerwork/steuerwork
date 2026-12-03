// Receipts and expenses of a case.
//
// Every test creates its own case, since the test database outlives a run.

import type { Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

/** Creates a case for 2026 and opens its receipts and expenses. */
async function openNewCase(page: Page) {
  const label = `Zahlungen ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
  await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
  await page.getByRole("link", { name: label }).click();
  await page.getByRole("link", { name: "Einnahmen und Ausgaben" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Einnahmen und Ausgaben");
  await expect(page.locator(".case-context")).toContainText(label);
}

type Kind = "Einnahme" | "Ausgabe";

async function fillEntry(page: Page, kind: Kind, date: string, amount: string, description: string) {
  await page.getByRole("radio", { name: kind, exact: true }).check();
  await page.getByRole("textbox", { name: "Zahlungsdatum" }).fill(date);
  await page.getByRole("textbox", { name: "Betrag in Euro" }).fill(amount);
  await page.getByRole("textbox", { name: "Beschreibung" }).fill(description);
}

async function addEntry(page: Page, kind: Kind, date: string, amount: string, description: string) {
  await page.getByRole("link", { name: "Eintrag hinzufügen" }).click();
  await fillEntry(page, kind, date, amount, description);
  await page.getByRole("button", { name: "Speichern" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Einnahmen und Ausgaben");
}

/** The sum shown for "Einnahmen" or "Ausgaben". */
const total = (page: Page, term: string) =>
  page.locator(".totals div").filter({ has: page.getByText(term, { exact: true }) }).locator("dd");

test.describe("without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("a correction replaces the counted amount and keeps the old one", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Einnahme", "15.03.2026", "30.000", "Honorar Projekt A");
    await addEntry(page, "Ausgabe", "01.02.2026", "6.000", "Software-Abonnement");

    await page.getByRole("link", { name: "Honorar Projekt A" }).click();
    await page.getByRole("link", { name: "Korrigieren" }).click();
    await expect(page.getByRole("textbox", { name: "Betrag in Euro" })).toHaveValue("30000,00");
    await page.getByRole("textbox", { name: "Betrag in Euro" }).fill("29.000");
    await page.getByRole("button", { name: "Korrektur speichern" }).click();

    const history = page.locator("table.history tbody tr");
    await expect(history).toHaveCount(2);
    await expect(history.nth(0)).toContainText("30.000,00 €");
    await expect(history.nth(1)).toContainText("Korrigiert");
    await expect(history.nth(1)).toContainText("29.000,00 €");

    await page.getByRole("link", { name: "Zurück zu Einnahmen und Ausgaben" }).click();
    await expect(page.locator("table.entries tbody tr")).toHaveCount(2);
    await expect(total(page, "Einnahmen")).toHaveText("29.000,00 € aus 1 Eintrag");
    await expect(page.locator("table.entries")).toContainText("Korrigiert");
  });

  test("a cancelled entry stays listed but no longer counts", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Ausgabe", "02.01.2026", "49,90", "Fachbuch");
    await page.getByRole("link", { name: "Fachbuch" }).click();
    await page.getByRole("link", { name: "Stornieren" }).click();
    await page.getByRole("button", { name: "Eintrag stornieren" }).click();

    await expect(page.getByRole("heading", { name: "Storniert" })).toBeVisible();
    await expect(page.getByRole("link", { name: "Korrigieren" })).toHaveCount(0);
    await page.getByRole("link", { name: "Zurück zu Einnahmen und Ausgaben" }).click();
    await expect(page.locator("table.entries tbody tr")).toHaveCount(1);
    await expect(page.locator("table.entries")).toContainText("Storniert");
    await expect(total(page, "Ausgaben")).toHaveText("0,00 € aus 0 Einträgen");
  });

  test("two entries are saved and added up", async ({ page }) => {
    await openNewCase(page);
    await expect(page.getByText("Noch keine Einnahmen oder Ausgaben erfasst.")).toBeVisible();

    await addEntry(page, "Einnahme", "15.03.2026", "30.000", "Honorar Projekt A");
    await addEntry(page, "Ausgabe", "01.02.2026", "6.000,00", "Software-Abonnement");

    const rows = page.locator("table.entries tbody tr");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(0)).toContainText("01.02.2026");
    await expect(rows.nth(0)).toContainText("6.000,00 €");
    await expect(rows.nth(1)).toContainText("Honorar Projekt A");
    await expect(total(page, "Einnahmen")).toHaveText("30.000,00 € aus 1 Eintrag");
    await expect(total(page, "Ausgaben")).toHaveText("6.000,00 € aus 1 Eintrag");
  });
});

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("entry page, correction and cancellation pass axe", async ({ page }) => {
      await openNewCase(page);
      await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar");
      await page.getByRole("link", { name: "Honorar" }).click();
      await expectNoAxeViolations(page);

      await page.getByRole("link", { name: "Korrigieren" }).click();
      await expectNoAxeViolations(page);
      await page.getByRole("textbox", { name: "Zahlungsdatum" }).fill("15.03.2025");
      await page.getByRole("button", { name: "Korrektur speichern" }).click();
      await expect(page.locator(".error-summary")).toBeFocused();
      await expectNoAxeViolations(page);
      await page.getByRole("textbox", { name: "Zahlungsdatum" }).fill("16.03.2026");
      await page.getByRole("button", { name: "Korrektur speichern" }).click();
      await expect(page.locator("table.history tbody tr")).toHaveCount(2);
      await expectNoAxeViolations(page);

      await page.getByRole("link", { name: "Stornieren" }).click();
      await expectNoAxeViolations(page);
      await page.getByRole("button", { name: "Eintrag stornieren" }).click();
      await expect(page.getByRole("heading", { name: "Storniert" })).toBeVisible();
      await expectNoAxeViolations(page);

      await page.getByRole("link", { name: "Zurück zu Einnahmen und Ausgaben" }).click();
      await expectNoAxeViolations(page);
    });

    test("list, form and errors pass axe", async ({ page }) => {
      await openNewCase(page);
      await expectNoAxeViolations(page);

      await page.getByRole("link", { name: "Eintrag hinzufügen" }).click();
      await expectNoAxeViolations(page);

      await page.getByRole("textbox", { name: "Betrag in Euro" }).fill("12.50");
      await page.getByRole("button", { name: "Speichern" }).click();
      await expect(page).toHaveTitle(/^Fehler: /);
      const summary = page.locator(".error-summary");
      await expect(summary).toBeFocused();
      await expect(summary.getByRole("link")).toHaveCount(4);
      await expectNoAxeViolations(page);

      const amount = page.getByRole("textbox", { name: "Betrag in Euro" });
      await expect(amount).toHaveValue("12.50");
      await expect(amount).toHaveAccessibleDescription(/Cent mit einem Komma abtrennen/);
      await summary.getByRole("link", { name: /Cent mit einem Komma/ }).click();
      await expect(amount).toBeFocused();

      await fillEntry(page, "Einnahme", "15.03.2026", "12,50", "Honorar");
      await page.getByRole("button", { name: "Speichern" }).click();
      await expect(page.locator("table.entries tbody tr")).toHaveCount(1);
      await expectNoAxeViolations(page);
    });
  });
}

test("a double click on save stores the entry once", async ({ page }) => {
  await openNewCase(page);
  await page.getByRole("link", { name: "Eintrag hinzufügen" }).click();
  await fillEntry(page, "Ausgabe", "02.01.2026", "49,90", "Fachbuch");
  await page.getByRole("button", { name: "Speichern" }).dblclick();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Einnahmen und Ausgaben");
  await expect(page.locator("table.entries tbody tr")).toHaveCount(1);
  await expect(total(page, "Ausgaben")).toHaveText("49,90 € aus 1 Eintrag");
});

test("the keyboard alone adds an entry", async ({ page }) => {
  await openNewCase(page);
  await page.getByRole("link", { name: "Eintrag hinzufügen" }).focus();
  await page.keyboard.press("Enter");
  await page.getByRole("radio", { name: "Einnahme", exact: true }).focus();
  await page.keyboard.press("Space");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("textbox", { name: "Zahlungsdatum" })).toBeFocused();
  await page.keyboard.type("15.03.2026");
  await page.keyboard.press("Tab");
  await page.keyboard.type("100");
  await page.keyboard.press("Tab");
  await page.keyboard.type("Honorar");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Speichern" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator("table.entries tbody tr")).toHaveCount(1);
});

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  for (const scheme of ["light", "dark"] as const) {
    test(`form, list and entry page reflow without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await openNewCase(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);

      await page.getByRole("link", { name: "Eintrag hinzufügen" }).click();
      expect(await width()).toBeLessThanOrEqual(320);
      await fillEntry(page, "Ausgabe", "01.02.2026", "1.234.567,89", "Eine recht lange Beschreibung einer Zahlung");
      await page.getByRole("button", { name: "Speichern" }).click();
      await expect(page.locator("table.entries tbody tr")).toHaveCount(1);
      expect(await width()).toBeLessThanOrEqual(320);

      // The longest description, with a reference too long for any line,
      // wraps inside the table instead of widening it.
      const reference = "SVWZ+" + "RE2026014KUNDENNUMMER4711".repeat(4);
      const longest = (reference + " " + "Leistungszeitraum Januar bis März ".repeat(10)).slice(0, 300).trim();
      await page.getByRole("link", { name: "Eintrag hinzufügen" }).click();
      await fillEntry(page, "Einnahme", "02.02.2026", "1,00", longest);
      await page.getByRole("button", { name: "Speichern" }).click();
      await expect(page.locator("table.entries tbody tr")).toHaveCount(2);
      expect(await width()).toBeLessThanOrEqual(320);
      const cell = page.locator("table.entries td.description").filter({ hasText: "SVWZ+" });
      expect((await cell.boundingBox())!.width).toBeLessThanOrEqual(320);

      // Measure only once the next page has loaded with its styles.
      await page.getByRole("link", { name: "Eine recht lange Beschreibung" }).click();
      await page.waitForURL(/\/entries\/[0-9a-f-]+$/);
      expect(await width()).toBeLessThanOrEqual(320);
      await page.getByRole("link", { name: "Korrigieren" }).click();
      await page.waitForURL(/\/correct$/);
      expect(await width()).toBeLessThanOrEqual(320);
    });
  }
});
