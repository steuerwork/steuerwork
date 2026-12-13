// Pasting a table or uploading a CSV or ODS file into a case and previewing it.
//
// Every test creates its own case, since the test database outlives a run.

import * as path from "node:path";
import type { Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

/** Creates a case for 2026 and opens its paste form. */
async function openImport(page: Page) {
  const label = `Import ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
  await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
  await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name: "Einnahmen und Ausgaben" }).click();
  await page.getByRole("link", { name: "Aus Tabelle einfügen" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Aus Tabelle einfügen");
}

const table = (page: Page) => page.getByRole("textbox", { name: "Eingefügte Tabelle" });

/** A list of expenses as a spreadsheet copies it: tabs, no signs. */
const EXPENSES = "Datum\tWofür\tBetrag\n15.01.2026\tBüromaterial\t12,50\n20.01.2026\tFachbuch\t39,00\n";

/** A bank export with one row in dollars and one from last year. */
const BANK =
  "Kontoinhaber;Erika Mustermann\n" +
  "Buchungstag;Valuta;Empfänger;Verwendungszweck;Umsatz;Währung;S/H\n" +
  "02.01.2026;02.01.2026;Beispiel GmbH;RE 2026-001;1.500,00;EUR;H\n" +
  "05.01.2026;05.01.2026;Hosting AG;Server Januar;19,99;EUR;S\n" +
  "07.01.2026;07.01.2026;Shop;Kabel;5,00;USD;S\n" +
  "31.12.2025;31.12.2025;Kunde;Alt;100,00;EUR;H\n";

const preview = (page: Page) => page.locator("table.import-preview tbody tr");

/** A bank export in Windows-1252, as many German banks still write it. */
const BANK_1252 = {
  name: "Umsätze-Girokonto-2026-01-01-bis-2026-03-31-Erika-Mustermann.csv",
  mimeType: "text/csv",
  buffer: Buffer.from(
    "Buchungstag;Verwendungszweck;Betrag\r\n" +
      "15.01.2026;Honorar Müller;1.200,00\r\n" +
      "20.01.2026;Bürobedarf;-49,90\r\n",
    "latin1",
  ),
};

const fileInput = (page: Page) => page.getByLabel(/Datei wählen/);

/** A LibreOffice Calc file with two sheets, formulas and a hidden row. */
const ODS = path.join(__dirname, "../../fixtures/import/zahlungen.ods");
/** The same table saved by LibreOffice as an Excel workbook. */
const XLSX = path.join(__dirname, "../../fixtures/import/zahlungen.xlsx");

/** Uploads ODS and waits for its preview. */
async function previewOds(page: Page) {
  await fileInput(page).setInputFiles(ODS);
  await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
  await expect(page.getByRole("heading", { name: "Alle 5 Zeilen lesbar" })).toBeVisible();
}

/** Uploads BANK_1252, which UTF-8 can't read, and reads it as Windows-1252. */
async function previewBankFile(page: Page) {
  await fileInput(page).setInputFiles(BANK_1252);
  await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
  await expect(page.locator(".error-summary")).toContainText("Zeile 2 ist nicht in UTF-8 geschrieben.");
  await expect(page.getByText(BANK_1252.name)).toBeVisible();
  await page.getByRole("combobox", { name: "Zeichensatz" }).selectOption("windows-1252");
  await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
  await expect(page.getByRole("heading", { name: "Alle 2 Zeilen lesbar" })).toBeVisible();
  await expect(preview(page).nth(1)).toContainText("Bürobedarf");
}

test.describe("without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("a list of expenses is previewed once the kind is chosen", async ({ page }) => {
    await openImport(page);
    await table(page).fill(EXPENSES);
    await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
    await expect(page.getByText("Nicht jede Spalte ließ sich erkennen.")).toBeVisible();
    await expect(page.getByRole("combobox", { name: "Trennzeichen" })).toContainText("erkannt: Tabulator");
    await expect(table(page)).toHaveValue(EXPENSES);

    await page.getByRole("combobox", { name: "Einnahme oder Ausgabe" }).selectOption("expense");
    await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
    await expect(page.getByRole("heading", { name: "Alle 2 Zeilen lesbar" })).toBeVisible();
    await expect(preview(page)).toHaveCount(2);
    await expect(preview(page).nth(1)).toContainText("Ausgabe");
    await expect(page.locator(".preview .totals")).toContainText("51,50 €");

    // Nothing was stored.
    await page.getByRole("link", { name: "Zurück zu Einnahmen und Ausgaben" }).click();
    await expect(page.getByText("Noch keine Zahlung gespeichert.")).toBeVisible();
  });

  test("a Beleg-Nr. column is recognised and shown in the preview", async ({ page }) => {
    await openImport(page);
    await table(page).fill("Datum\tBeleg-Nr.\tWofür\tBetrag\n15.01.2026\tQ-17\tBüromaterial\t-12,50\n");
    await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
    await expect(page.getByRole("combobox", { name: "Beleg-Nr." })).toHaveValue("1");
    await expect(preview(page).first()).toContainText("Büromaterial · Beleg-Nr. Q-17");
  });

  test("previewed payments are taken over, and a second paste only when ticked", async ({ page }) => {
    await openImport(page);
    await takeOverExpenses(page);
    await expect(page.locator(".totals")).toContainText("51,50 €");
    await page.getByRole("link", { name: "Zur Liste" }).click();
    await expect(page.locator('table.entry-table input[value="Fachbuch"]')).toBeVisible();

    await page.getByRole("link", { name: "Aus Tabelle einfügen" }).click();
    await table(page).fill(EXPENSES);
    await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
    await page.getByRole("combobox", { name: "Einnahme oder Ausgabe" }).selectOption("expense");
    await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
    await expect(page.getByText("Keine Zeile zum Übernehmen.")).toBeVisible();
    await expect(page.locator("#line-3")).toContainText("Schon erfasst als „Fachbuch“");
    await expect(page.getByRole("link", { name: "übernommen worden" })).toBeVisible();

    await page.getByRole("checkbox", { name: "Zeile 3 trotzdem übernehmen" }).check();
    await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
    await expect(page.getByRole("checkbox", { name: "Zeile 3 trotzdem übernehmen" })).toBeChecked();
    await page.getByRole("button", { name: "1 Zahlung übernehmen" }).click();
    await expect(page.getByRole("heading", { name: "1 Zahlung übernommen" })).toBeVisible();
  });
});

test.describe("a CSV file without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("is read in the chosen character set and taken over", async ({ page }) => {
    await openImport(page);
    await previewBankFile(page);
    await expect(table(page)).toHaveCount(0);
    await page.getByRole("button", { name: "2 Zahlungen übernehmen" }).click();
    await expect(page.getByRole("heading", { name: "2 Zahlungen übernommen" })).toBeVisible();
    await expect(page.getByText(`Aus der Datei „${BANK_1252.name}“.`)).toBeVisible();
    await page.getByRole("link", { name: "Zur Liste" }).click();
    await expect(page.locator('table.entry-table input[value="Honorar Müller"]')).toBeVisible();
  });

  test("an Excel file is refused with what to do instead", async ({ page }) => {
    await openImport(page);
    await fileInput(page).setInputFiles(XLSX);
    await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
    const summary = page.locator(".error-summary");
    await expect(summary).toContainText("Das ist eine Excel-Datei (XLSX).");
    await summary.getByRole("link").click();
    await expect(fileInput(page)).toBeFocused();
    await expect(table(page)).toBeVisible();
  });
});

test.describe("an ODS file without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("is read from its stored values and taken over", async ({ page }) => {
    await openImport(page);
    await previewOds(page);
    await expect(page.getByRole("combobox", { name: "Tabellenblatt" })).toHaveValue("1");
    await expect(page.getByRole("combobox", { name: "Trennzeichen" })).toHaveCount(0);
    await expect(page.getByText("in der Tabelle ausgeblendet oder weggefiltert")).toBeVisible();
    await expect(page.locator("#line-3")).toContainText("Betrag aus einer Formel.");
    await expect(page.locator("#line-4")).toContainText("In der Tabelle ausgeblendet.");
    await expect(page.locator("#line-3")).toContainText("in der Datei steht −23,7524");

    await page.getByRole("combobox", { name: "Tabellenblatt" }).selectOption("2");
    await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
    await expect(page.getByRole("combobox", { name: "Tabellenblatt" })).toHaveValue("2");
    await expect(page.locator("table.import-preview")).toHaveCount(0);
    await page.getByRole("combobox", { name: "Tabellenblatt" }).selectOption("1");
    await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();

    await page.getByRole("button", { name: "5 Zahlungen übernehmen" }).click();
    await expect(page.getByRole("heading", { name: "5 Zahlungen übernommen" })).toBeVisible();
    await expect(page.getByText("Aus der Datei „zahlungen.ods“.")).toBeVisible();
  });
});

/** Pastes EXPENSES, previews it as expenses and takes both rows over. */
async function takeOverExpenses(page: Page) {
  await table(page).fill(EXPENSES);
  await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
  await page.getByRole("combobox", { name: "Einnahme oder Ausgabe" }).selectOption("expense");
  await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
  await page.getByRole("button", { name: "2 Zahlungen übernehmen" }).click();
  await expect(page.getByRole("heading", { name: "2 Zahlungen übernommen" })).toBeVisible();
}

/** Takes EXPENSES over once, then previews it again, so both rows are duplicates. */
async function previewDuplicates(page: Page) {
  await openImport(page);
  await takeOverExpenses(page);
  await page.getByRole("link", { name: "Weitere Tabelle einfügen" }).click();
  await table(page).fill(EXPENSES);
  await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
  await page.getByRole("combobox", { name: "Einnahme oder Ausgabe" }).selectOption("expense");
  await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
  await expect(page.getByRole("checkbox", { name: "Zeile 2 trotzdem übernehmen" })).toBeVisible();
}

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("form, preview and errors pass axe", async ({ page }) => {
      await openImport(page);
      await expectNoAxeViolations(page);

      await table(page).fill(BANK);
      await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
      await expect(page.getByRole("heading", { name: "2 von 4 Zeilen lesbar" })).toBeVisible();
      await expect(preview(page)).toHaveCount(4);
      await expect(page.locator("#line-5")).toContainText("In einer anderen Währung als Euro.");
      await expectNoAxeViolations(page);

      await page.getByRole("combobox", { name: "Zahlungsdatum" }).selectOption("");
      await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
      await expect(page).toHaveTitle(/^Fehler: /);
      const summary = page.locator(".error-summary");
      await expect(summary).toBeFocused();
      await expectNoAxeViolations(page);
      await summary.getByRole("link", { name: /Zahlungsdatum auswählen/ }).click();
      await expect(page.getByRole("combobox", { name: "Zahlungsdatum" })).toBeFocused();

      await table(page).fill('Datum;Betrag\n15.01.2026;"offen\n');
      await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
      await expect(summary).toContainText("wird nirgends geschlossen");
      await expectNoAxeViolations(page);
    });

    test("a file preview and its errors pass axe", async ({ page }) => {
      await openImport(page);
      await fileInput(page).setInputFiles(BANK_1252);
      await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
      await expect(page.locator(".error-summary")).toBeFocused();
      await expectNoAxeViolations(page);
      await page.locator(".error-summary").getByRole("link").click();
      await expect(page.getByRole("combobox", { name: "Zeichensatz" })).toBeFocused();
      await page.getByRole("combobox", { name: "Zeichensatz" }).selectOption("windows-1252");
      await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
      await expect(preview(page)).toHaveCount(2);
      await expectNoAxeViolations(page);
    });

    test("an ODS preview passes axe", async ({ page }) => {
      await openImport(page);
      await previewOds(page);
      await expectNoAxeViolations(page);
    });

    test("batch page and preview with duplicates pass axe", async ({ page }) => {
      await openImport(page);
      await takeOverExpenses(page);
      await expectNoAxeViolations(page);
      await page.getByRole("link", { name: "Weitere Tabelle einfügen" }).click();
      await table(page).fill(EXPENSES);
      await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
      await page.getByRole("combobox", { name: "Einnahme oder Ausgabe" }).selectOption("expense");
      await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
      await page.getByRole("checkbox", { name: "Zeile 2 trotzdem übernehmen" }).check();
      await expectNoAxeViolations(page);
    });
  });
}

test("the keyboard alone reaches the preview and a rejected row", async ({ page }) => {
  await openImport(page);
  await table(page).focus();
  await page.keyboard.insertText(BANK);
  await page.keyboard.press("Tab");
  await expect(fileInput(page)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Vorschau anzeigen" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(preview(page)).toHaveCount(4);
  await page.getByRole("link", { name: "Zeile 6" }).focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#line-6$/);
  await expect(page.locator("#line-6")).toBeInViewport();
});

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  for (const scheme of ["light", "dark"] as const) {
    test(`form and preview reflow without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await openImport(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);
      expect(await width()).toBeLessThanOrEqual(320);

      await table(page).fill(BANK);
      await page.getByRole("button", { name: "Vorschau anzeigen" }).click();
      await expect(preview(page)).toHaveCount(4);
      expect(await width()).toBeLessThanOrEqual(320);
    });

    test(`a file preview with a long file name reflows too (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await openImport(page);
      await previewBankFile(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);
      expect(await width()).toBeLessThanOrEqual(320);
    });

    test(`an ODS preview with its notes reflows too (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await openImport(page);
      await previewOds(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);
      expect(await width()).toBeLessThanOrEqual(320);
    });

    test(`duplicates and the batch page reflow too (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await previewDuplicates(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);
      expect(await width()).toBeLessThanOrEqual(320);
      await page.getByRole("checkbox", { name: "Zeile 2 trotzdem übernehmen" }).check();
      await page.getByRole("button", { name: "Vorschau aktualisieren" }).click();
      await page.getByRole("button", { name: "1 Zahlung übernehmen" }).click();
      await expect(page.getByRole("heading", { name: "1 Zahlung übernommen" })).toBeVisible();
      expect(await width()).toBeLessThanOrEqual(320);
    });
  }
});
