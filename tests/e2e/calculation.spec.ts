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
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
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
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Einnahmen und Ausgaben");
  // The first empty row comes after the saved payments.
  const saved = page.locator("table.entry-table tbody tr:has(th a)");
  const row = (await saved.count()) + 1;
  await page.getByRole("textbox", { name: `Zahlungsdatum, Zeile ${row}`, exact: true }).fill(date);
  await page.getByRole("textbox", { name: `Betrag in Euro, Zeile ${row}`, exact: true }).fill(kind === "Ausgabe" ? `-${amount}` : amount);
  await page.getByRole("textbox", { name: `Beschreibung, Zeile ${row}`, exact: true }).fill(description);
  await page.getByRole("button", { name: "Zahlungen speichern" }).click();
  // Only the page after this save has one more saved row; the heading
  // alone may still be the previous save's.
  await expect(saved).toHaveCount(row);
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

    // The steps are shown without opening anything.
    const trace = page.locator("ol.trace");
    await expect(trace.locator("> li")).toHaveCount(3);
    await expect(trace.getByText("§ 4 Abs. 3 Satz 1 EStG")).toBeVisible();
    await expect(trace.getByRole("link", { name: "§ 11 EStG", exact: true }).first()).toHaveAttribute(
      "href",
      "https://www.gesetze-im-internet.de/estg/__11.html",
    );
  });

  test("each total leads to its step and the payments it adds up", async ({ page }) => {
    await openCalculatedCase(page);
    // Every line carries a bar, drawn to the scale of the receipts.
    const bars = page.locator("table.calculation meter.bar");
    await expect(bars).toHaveCount(3);
    await expect(bars.nth(1)).toHaveAttribute("value", "600000");
    await expect(bars.nth(1)).toHaveAttribute("max", "3000000");

    await row(page, /^abzüglich Betriebsausgaben/).getByRole("link", { name: "abzüglich Betriebsausgaben" }).click();
    await expect(page).toHaveURL(/#expenses$/);
    const step = page.locator("li#expenses");
    await expect(step).toContainText("Betriebsausgaben: 6.000,00 €");
    const payments = step.getByRole("table", { name: "Gezählte Betriebsausgaben" });
    await expect(payments).toBeHidden();
    await step.getByText("2 Ausgaben anzeigen").click();
    // By payment date, with the step's sum below.
    await expect(payments.locator("tbody tr")).toHaveCount(2);
    await expect(payments.locator("tbody tr").first()).toContainText("Softwareabos und Weiterbildung");
    await expect(payments.locator("tbody tr").first()).toContainText("15.04.2026");
    await expect(payments.locator("tfoot")).toContainText("6.000,00 €");
    await payments.getByRole("link", { name: "Fachliteratur" }).click();
    await expect(page.getByRole("heading", { level: 1 })).toContainText("Fachliteratur");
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
      await expect(row(page, "Verlust").locator("meter.bar-loss")).toBeVisible();
      await page.getByText("1 Ausgabe anzeigen").click();
      await expectNoAxeViolations(page);
    });
  });
}

test("the keyboard alone opens the payments of a step", async ({ page }) => {
  await openCalculatedCase(page);
  const summary = page.locator("details.payments summary").first();
  for (let presses = 0; presses < 40; presses++) {
    await page.keyboard.press("Tab");
    if (await summary.evaluate((element) => element === document.activeElement)) break;
  }
  await expect(summary).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator("details.payments").first()).toHaveAttribute("open", "");
});

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  for (const scheme of ["light", "dark"] as const) {
    test(`the calculation reflows without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await openCalculatedCase(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);
      expect(await width()).toBeLessThanOrEqual(320);
      await page.getByText("2 Einnahmen anzeigen").click();
      await page.getByText("2 Ausgaben anzeigen").click();
      expect(await width()).toBeLessThanOrEqual(320);
      // The payments and the months fit without scrolling sideways, amounts included.
      for (const region of await page.locator("details.payments .table-scroll, .months-region").all()) {
        expect(await region.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
      }
    });
  }
});

test("the trace leads to its explanation and back", async ({ page }) => {
  await openCalculatedCase(page);
  const calculation = page.url();
  await page.getByRole("link", { name: "Erklärung im Steuerwissen: Gewinn in der Einnahmenüberschussrechnung" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Gewinn in der Einnahmenüberschussrechnung");
  await page.getByRole("link", { name: "Zurück zur Berechnung" }).click();
  await expect(page).toHaveURL(calculation);
});

test("the months show when money came in and went out", async ({ page }) => {
  await openCalculatedCase(page);
  const months = page.getByRole("table", { name: "Einnahmen und Ausgaben je Monat" });
  const month = (name: string) => months.locator("tr").filter({ has: page.getByRole("rowheader", { name, exact: true }) });
  await expect(months.locator("tbody tr")).toHaveCount(12);
  await expect(month("März")).toContainText("18.000,00 €");
  await expect(month("April")).toContainText("4.500,00 €");
  await expect(month("Februar")).toContainText("keine");
  // The largest month, March, fills its track; the others are drawn to its scale.
  await expect(month("März").locator("meter.bar-receipts")).toHaveAttribute("value", "1800000");
  await expect(month("September").locator("meter.bar-receipts")).toHaveAttribute("max", "1800000");
  await expect(month("Jahr")).toContainText("30.000,00 €");
});
