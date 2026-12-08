// The overview of one case: the next step, the steps and the figures.
//
// Every test creates its own case, since the test database outlives a run.
// Expected amounts are worked out by hand from the entries entered.

import type { Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

/** The answer that fits the supported scope, per question in order. */
const FITTING = ["Ja", "Ja", "Ja", "Ja", "Ja", "Ja", "Ja", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein"] as const;

/** A link of the main navigation. */
const nav = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name, exact: true });

/** Creates a case for 2026 and opens its overview from the case list. */
async function newCase(page: Page) {
  const label = `Übersicht ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
  await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
  await page.getByRole("link", { name: label }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
  return label;
}

/** Follows the next step from the overview and answers every question. */
async function answerFitting(page: Page) {
  await page.getByRole("link", { name: "Steuerinterview beginnen" }).click();
  for (const [index, answer] of FITTING.entries()) {
    await expect(page.getByText(/^Frage \d+ von \d+$/)).toHaveText(`Frage ${index + 1} von ${FITTING.length}`);
    await page.getByRole("radio", { name: answer, exact: true }).check();
    await page.getByRole("button", { name: "Speichern" }).click();
  }
  await expect(page.getByRole("heading", { name: "Im unterstützten Umfang" })).toBeVisible();
}

/** A case with 3,000 € received and 1,000 € paid, on its overview. */
async function calculatedCase(page: Page) {
  await newCase(page);
  await answerFitting(page);
  await nav(page, "Übersicht").click();
  await page.getByRole("link", { name: "Einnahmen und Ausgaben erfassen" }).click();
  const rows = [
    ["03.02.2026", "3000", "Honorar"],
    ["10.05.2026", "-1000", "Laptop"],
  ];
  for (const [index, [date, amount, description]] of rows.entries()) {
    const row = index + 1;
    await page.getByRole("textbox", { name: `Zahlungsdatum, Zeile ${row}`, exact: true }).fill(date);
    await page.getByRole("textbox", { name: `Betrag in Euro, Zeile ${row}`, exact: true }).fill(amount);
    await page.getByRole("textbox", { name: `Beschreibung, Zeile ${row}`, exact: true }).fill(description);
  }
  await page.getByRole("button", { name: "Zahlungen speichern" }).click();
  await expect(page.getByRole("heading", { name: "2 neue Zahlungen gespeichert" })).toBeVisible();
  await nav(page, "Übersicht").click();
}

const metric = (page: Page, label: string) => page.locator(".metric", { has: page.getByText(label, { exact: true }) });

test("the overview leads through the case one next step at a time", async ({ page }) => {
  const label = await newCase(page);
  await expect(nav(page, "Übersicht")).toHaveAttribute("aria-current", "page");
  await expect(page.getByText("0 von 3 Schritten erledigt")).toBeVisible();
  await expect(metric(page, "Gewinn")).toContainText("Nicht ermittelt");

  await calculatedCase(page);
  await expect(page.getByText("3 von 3 Schritten erledigt")).toBeVisible();
  // 3,000 − 1,000 = 2,000.
  await expect(metric(page, "Einnahmen")).toContainText("3.000,00 €");
  await expect(metric(page, "Ausgaben")).toContainText("1.000,00 €");
  await expect(metric(page, "Gewinn")).toContainText("2.000,00 €");
  await expect(page.getByText("In dieser Version nicht möglich")).toBeVisible();
  await page.getByRole("link", { name: "Berechnung prüfen" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Berechnung");

  // „Alle Steuerfälle“ leads back to the list of cases.
  await page.getByRole("link", { name: "Alle Steuerfälle" }).click();
  await expect(page).toHaveURL("/");
  await expect(page.getByRole("link", { name: label })).toBeVisible();
});

test("the explanation leads back to the overview", async ({ page }) => {
  await newCase(page);
  await page.getByRole("link", { name: /^Erklärung im Steuerwissen/ }).click();
  await page.getByRole("link", { name: "Zurück zur Übersicht" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
});

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("a new and a calculated case pass axe", async ({ page }) => {
      await newCase(page);
      await expectNoAxeViolations(page);
      await calculatedCase(page);
      await expectNoAxeViolations(page);
    });
  });
}

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  test("the page doesn't scroll sideways", async ({ page }) => {
    await calculatedCase(page);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBe(0);
  });
});
