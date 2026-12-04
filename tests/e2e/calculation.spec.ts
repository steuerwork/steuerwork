// The calculation of a case.
//
// Every test creates its own case, since the test database outlives a run.
// Expected amounts are worked out by hand from the entries entered.

import type { Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

/** The answer that fits the supported scope, per question in order. */
const FITTING = ["Ja", "Ja", "Ja", "Ja", "Ja", "Ja", "Ja", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein"] as const;

/** Creates a case for 2026 and returns its label. */
async function newCase(page: Page) {
  const label = `Berechnung ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
  await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
  await page.getByRole("link", { name: label }).click();
  return label;
}

async function answerFitting(page: Page) {
  await page.getByRole("link", { name: "Steuerinterview beginnen" }).click();
  for (const [index, answer] of FITTING.entries()) {
    // Answer only once the next question's page is there, not the one just left.
    await expect(page.getByText(/^Frage \d+ von \d+$/)).toHaveText(`Frage ${index + 1} von ${FITTING.length}`);
    await page.getByRole("radio", { name: answer, exact: true }).check();
    await page.getByRole("button", { name: "Speichern" }).click();
  }
  await expect(page.getByRole("heading", { name: "Im unterstützten Umfang" })).toBeVisible();
}

async function addEntry(page: Page, kind: "Einnahme" | "Ausgabe", date: string, amount: string, description: string) {
  // The first empty row comes after the saved payments.
  const row = (await page.locator("table.entry-table tbody tr:has(th a)").count()) + 1;
  await page.getByRole("textbox", { name: `Zahlungsdatum, Zeile ${row}`, exact: true }).fill(date);
  await page.getByRole("textbox", { name: `Betrag in Euro, Zeile ${row}`, exact: true }).fill(kind === "Ausgabe" ? `-${amount}` : amount);
  await page.getByRole("textbox", { name: `Beschreibung, Zeile ${row}`, exact: true }).fill(description);
  await page.getByRole("button", { name: "Zahlungen speichern" }).click();
  await expect(page.getByRole("heading", { name: "1 neue Zahlung gespeichert" })).toBeVisible();
}

/** An eligible case with 30,000 € received and 6,000 € paid, on its calculation page. */
async function openCalculatedCase(page: Page) {
  await newCase(page);
  await answerFitting(page);
  await nav(page, "Einnahmen und Ausgaben").click();
  await addEntry(page, "Einnahme", "15.03.2026", "18.000", "Honorar März");
  await addEntry(page, "Einnahme", "15.09.2026", "12.000", "Honorar September");
  await addEntry(page, "Ausgabe", "15.04.2026", "4.500", "Softwareabos und Weiterbildung");
  await addEntry(page, "Ausgabe", "15.11.2026", "1.500", "Fachliteratur");
  await nav(page, "Berechnung").click();
  await page.waitForURL(/\/calculation$/);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Berechnung");
}

/** A link of the main navigation. */
const nav = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name, exact: true });

const row = (page: Page, name: string | RegExp) =>
  page.locator("table.calculation tr").filter({ has: page.getByRole("rowheader", { name }) });

test.describe("without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("an eligible case shows profit, steps and sources", async ({ page }) => {
    await openCalculatedCase(page);
    await expect(nav(page, "Berechnung")).toHaveAttribute("aria-current", "page");
    await expect(row(page, /^Betriebseinnahmen/)).toContainText("30.000,00 €");
    await expect(row(page, /^abzüglich Betriebsausgaben/)).toContainText("6.000,00 €");
    await expect(row(page, "Gewinn")).toContainText("24.000,00 €");
    await expect(page.getByText("Alle Zahlungen des Jahres sind erfasst, keine doppelt.")).toBeVisible();

    const trace = page.locator("details.trace");
    await expect(trace.getByText("§ 4 Abs. 3 Satz 1 EStG")).toBeHidden();
    await page.getByText("Schritte und Rechtsgrundlagen anzeigen").click();
    await expect(trace.locator("ol > li")).toHaveCount(3);
    await expect(trace.getByText("§ 4 Abs. 3 Satz 1 EStG")).toBeVisible();
    await expect(trace.getByRole("link", { name: "§ 11 EStG bei Gesetze im Internet" }).first()).toHaveAttribute(
      "href",
      "https://www.gesetze-im-internet.de/estg/__11.html",
    );
  });

  test("an open interview blocks the calculation and names why", async ({ page }) => {
    await newCase(page);
    await nav(page, "Berechnung").click();
    await expect(page.getByRole("heading", { name: "Noch keine Berechnung möglich" })).toBeVisible();
    await expect(page.getByText("16 Fragen im Steuerinterview sind noch nicht beantwortet.")).toBeVisible();
    await expect(page.getByText("Nicht ermittelt")).toBeVisible();
    await expect(page.locator("table.calculation")).toHaveCount(0);
    await page.getByRole("link", { name: "Zum Steuerinterview" }).click();
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Steuerinterview");
  });
});

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("blocked and calculated pages pass axe", async ({ page }) => {
      await newCase(page);
      await nav(page, "Berechnung").click();
      await expectNoAxeViolations(page);

      await nav(page, "Steuerinterview").click();
      await answerFitting(page);
      await nav(page, "Einnahmen und Ausgaben").click();
      await addEntry(page, "Ausgabe", "02.01.2026", "250,50", "Fachbuch");
      await nav(page, "Berechnung").click();
      // 0 − 250.50 = −250.50.
      await expect(row(page, "Verlust")).toContainText("−250,50 €");
      await page.getByText("Schritte und Rechtsgrundlagen anzeigen").click();
      await expectNoAxeViolations(page);
    });
  });
}

test("the keyboard alone opens the steps", async ({ page }) => {
  await openCalculatedCase(page);
  const summary = page.locator("details.trace summary");
  for (let presses = 0; presses < 40; presses++) {
    await page.keyboard.press("Tab");
    if (await summary.evaluate((element) => element === document.activeElement)) break;
  }
  await expect(summary).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator("details.trace")).toHaveAttribute("open", "");
});

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  for (const scheme of ["light", "dark"] as const) {
    test(`the calculation reflows without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await openCalculatedCase(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);
      expect(await width()).toBeLessThanOrEqual(320);
      await page.getByText("Schritte und Rechtsgrundlagen anzeigen").click();
      expect(await width()).toBeLessThanOrEqual(320);
    });
  }
});
