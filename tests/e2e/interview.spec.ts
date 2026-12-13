// The eligibility interview of a case.
//
// Every test creates its own case, since the test database outlives a run.

import type { Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

/** The answer that fits the supported scope, per question in order. */
const FITTING = ["Ja", "Ja", "Ja", "Ja", "Ja", "Ja", "Ja", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein"] as const;

/** Creates a case for `year` and opens its interview summary. */
async function openNewCase(page: Page, year = "2026") {
  const label = `Interview ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill(year);
  await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
  await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name: "Steuerinterview" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Steuerinterview");
  await expect(page.locator(".case-context")).toContainText(label);
}

async function choose(page: Page, answer: string) {
  await page.getByRole("radio", { name: answer, exact: true }).check();
  await page.getByRole("button", { name: "Speichern" }).click();
}

test.describe("without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("an eligible case advances through every question", async ({ page }) => {
    await openNewCase(page);
    await expect(page.getByRole("heading", { name: "Noch offen" })).toBeVisible();
    await page.getByRole("link", { name: "Steuerinterview beginnen" }).click();

    for (const [index, answer] of FITTING.entries()) {
      await expect(page.getByText(/^Frage \d+ von \d+$/)).toHaveText(`Frage ${index + 1} von 16`);
      // A new question starts without a preselected answer.
      await expect(page.locator('input[name="answer"]:checked')).toHaveCount(0);
      await choose(page, answer);
    }

    await expect(page).toHaveURL(/\/interview$/);
    await expect(page.getByRole("heading", { name: "Im unterstützten Umfang" })).toBeVisible();
    await expect(page.locator(".answer-list li")).toHaveCount(16);
    await expect(page.locator(".answer-list .status", { hasText: "Passt" })).toHaveCount(16);
  });

  test("an answer outside the scope blocks, explains and can be changed", async ({ page }) => {
    await openNewCase(page);
    await page.getByRole("link", { name: "Private Mitnutzung" }).click();
    await choose(page, "Ja");

    const panel = page.locator(".status-panel");
    await expect(panel.getByRole("heading")).toHaveText("Nicht unterstützt");
    await expect(panel).toContainText("Gespeicherte Antwort: Ja");
    await expect(page.getByRole("radio", { name: "Ja", exact: true })).toBeChecked();

    await page.getByRole("link", { name: "Zur Zusammenfassung" }).click();
    await expect(page.getByRole("heading", { name: "Nicht unterstützt" })).toBeVisible();

    await page.getByRole("link", { name: "Private Mitnutzung" }).click();
    await choose(page, "Nein");
    await page.getByRole("link", { name: "Zur Zusammenfassung" }).click();
    await expect(page.getByRole("heading", { name: "Noch offen" })).toBeVisible();
  });
});

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("summary, blocked and unclear questions pass axe", async ({ page }) => {
      await openNewCase(page);
      await expectNoAxeViolations(page);

      await page.getByRole("link", { name: "Darlehen und Kredite" }).click();
      await expectNoAxeViolations(page);
      await choose(page, "Ja");
      await expect(page.locator(".status-panel")).toContainText("Nicht unterstützt");
      await expectNoAxeViolations(page);

      await choose(page, "Weiß nicht");
      await expect(page.locator(".status-panel")).toContainText("Noch ungeklärt");
      await expectNoAxeViolations(page);

      await page.getByRole("link", { name: "Zur Zusammenfassung" }).click();
      await expect(page.getByRole("heading", { name: "Nicht unterstützt" })).toHaveCount(0);
      await expectNoAxeViolations(page);
    });

    test("saving without a choice is explained next to the question", async ({ page }) => {
      await openNewCase(page);
      await page.getByRole("link", { name: "Wohnsitz in Deutschland" }).click();
      await page.getByRole("button", { name: "Speichern" }).click();

      await expect(page).toHaveTitle(/^Fehler: /);
      const summary = page.locator(".error-summary");
      await expect(summary).toBeFocused();
      await expectNoAxeViolations(page);

      await expect(page.locator(".question-form fieldset")).toHaveAccessibleDescription(/Eine Antwort auswählen/);
      await summary.getByRole("link").click();
      await expect(page.getByRole("radio", { name: "Ja", exact: true })).toBeFocused();
    });
  });
}

test("an unsupported year is named on the summary", async ({ page }) => {
  await openNewCase(page, "2025");
  await expect(page.getByRole("heading", { name: "Nicht unterstützt" })).toBeVisible();
  await expect(page.locator(".status-panel")).toContainText("Für das Steuerjahr 2025 hat SteuerWork keine Regeln.");
  await expect(page.getByRole("link", { name: "Steuerinterview beginnen" })).toHaveCount(0);
});

test("the keyboard alone answers a question", async ({ page }) => {
  await openNewCase(page);
  await page.getByRole("link", { name: "Steuerinterview beginnen" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText(/^Frage \d+ von \d+$/)).toHaveText("Frage 1 von 16");

  await page.getByRole("radio", { name: "Ja", exact: true }).focus();
  await page.keyboard.press("Space");
  await expect(page.getByRole("radio", { name: "Ja", exact: true })).toBeChecked();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Speichern" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByText(/^Frage \d+ von \d+$/)).toHaveText("Frage 2 von 16");
});

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  for (const scheme of ["light", "dark"] as const) {
    test(`question and summary reflow without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await openNewCase(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);
      expect(await width()).toBeLessThanOrEqual(320);

      await page.getByRole("link", { name: "Umsatzsteuer trotz Kleinunternehmerregelung" }).click();
      await choose(page, "Ja");
      await expect(page.locator(".status-panel")).toBeVisible();
      expect(await width()).toBeLessThanOrEqual(320);
    });
  }
});
