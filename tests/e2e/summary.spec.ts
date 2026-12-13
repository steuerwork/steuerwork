// The summary of a case, for printing or saving as a PDF.
//
// Every test creates its own case, since the test database outlives a run.
// Expected amounts are worked out by hand from the entries entered.

import type { Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

/** The answer that fits the supported scope, per question in order. */
const FITTING = ["Ja", "Ja", "Ja", "Ja", "Ja", "Ja", "Ja", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein", "Nein"] as const;

/** Creates a case for 2026 and opens its overview. */
async function newCase(page: Page) {
  const label = `Zusammenfassung ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
  await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
  await page.getByRole("link", { name: label }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
  return label;
}

async function answerFitting(page: Page) {
  await page.getByRole("link", { name: "Steuerinterview beginnen" }).click();
  for (const [index, answer] of FITTING.entries()) {
    await expect(page.getByText(/^Frage \d+ von \d+$/)).toHaveText(`Frage ${index + 1} von ${FITTING.length}`);
    await page.getByRole("radio", { name: answer, exact: true }).check();
    await page.getByRole("button", { name: "Speichern" }).click();
  }
  await expect(page.getByRole("heading", { name: "Im unterstützten Umfang" })).toBeVisible();
}

/** Enters payments as [date, amount, description] on the entries page. */
async function enter(page: Page, rows: [string, string, string][]) {
  await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name: "Einnahmen und Ausgaben" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Einnahmen und Ausgaben");
  // The first empty row comes after the saved payments.
  const savedRows = page.locator("table.entry-table tbody tr:has(th a)");
  const saved = await savedRows.count();
  for (const [index, [date, amount, description]] of rows.entries()) {
    const row = saved + index + 1;
    await page.getByRole("textbox", { name: `Zahlungsdatum, Zeile ${row}`, exact: true }).fill(date);
    await page.getByRole("textbox", { name: `Betrag in Euro, Zeile ${row}`, exact: true }).fill(amount);
    await page.getByRole("textbox", { name: `Beschreibung, Zeile ${row}`, exact: true }).fill(description);
  }
  await page.getByRole("button", { name: "Zahlungen speichern" }).click();
  await expect(savedRows).toHaveCount(saved + rows.length);
  await expect(page.getByRole("heading", { name: rows.length === 1 ? "1 neue Zahlung gespeichert" : `${rows.length} neue Zahlungen gespeichert` })).toBeVisible();
}

/** A case with 3,500 € received and 1,000 € paid, on its overview. */
async function calculatedCase(page: Page) {
  const label = await newCase(page);
  await answerFitting(page);
  await enter(page, [
    ["03.02.2026", "3000", "Honorar Februar"],
    ["10.05.2026", "-1000", "Laptop"],
    ["20.11.2026", "500", "Honorar November"],
  ]);
  await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name: "Übersicht" }).click();
  return label;
}

async function openSummary(page: Page) {
  await page.getByRole("link", { name: "Zusammenfassung zum Ausdrucken" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Zusammenfassung");
}

const code = (page: Page) => page.locator(".data-code").textContent();

test("the summary of a calculated case lists the result, the payments and the sources", async ({ page }) => {
  const label = await calculatedCase(page);
  await openSummary(page);
  await expect(page.locator(".entry-values").first()).toContainText(label);
  await expect(page.locator(".data-code")).toHaveText(/^[0-9A-F]{4} [0-9A-F]{4}$/);

  // 3,000 + 500 = 3,500; 3,500 − 1,000 = 2,500.
  const result = page.getByRole("table", { name: "Berechnung des Gewinns" });
  await expect(result.getByRole("row", { name: /Betriebseinnahmen/ })).toContainText("3.500,00 €");
  await expect(result.getByRole("row", { name: /Gewinn/ })).toContainText("2.500,00 €");
  await expect(page.getByRole("table", { name: "Einnahmen und Ausgaben je Monat" })).toBeVisible();

  const receipts = page.getByRole("table", { name: "Einnahmen", exact: true });
  await expect(receipts.getByRole("row")).toHaveCount(4);
  await expect(receipts.getByRole("row", { name: "Summe" })).toContainText("3.500,00 €");
  const expenses = page.getByRole("table", { name: "Ausgaben", exact: true });
  await expect(expenses.getByRole("row", { name: /Laptop/ })).toContainText("10.05.2026");
  await expect(expenses.getByRole("row", { name: "Summe" })).toContainText("1.000,00 €");

  await expect(page.getByRole("heading", { name: "Angaben im Steuerinterview" })).toBeVisible();
  await expect(page.getByText("https://www.gesetze-im-internet.de/").first()).toBeVisible();
  await expect(page.getByText(/^[0-9a-f]{64}$/).first()).toBeVisible();

  // The script shows the print button.
  await expect(page.getByRole("button", { name: "Drucken oder als PDF speichern" })).toBeVisible();

  await page.getByRole("link", { name: "Zurück zur Übersicht" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
});

test("the code changes with every saved change", async ({ page }) => {
  await calculatedCase(page);
  await openSummary(page);
  const before = await code(page);
  await page.reload();
  expect(await code(page)).toBe(before);
  await enter(page, [["01.12.2026", "-20", "Porto"]]);
  await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name: "Berechnung" }).click();
  await openSummary(page);
  expect(await code(page)).not.toBe(before);
  // 1,000 + 20 = 1,020.
  await expect(page.getByRole("table", { name: "Ausgaben", exact: true }).getByRole("row", { name: "Summe" })).toContainText("1.020,00 €");
});

test("the payments download as a CSV file named after the code", async ({ page }) => {
  await calculatedCase(page);
  await openSummary(page);
  const shown = (await code(page))?.replace(" ", "");
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("link", { name: "Zahlungen als Tabelle herunterladen (CSV)" }).click(),
  ]);
  expect(download.suggestedFilename()).toBe(`zahlungen-2026-${shown}.csv`);
  const stream = await download.createReadStream();
  const chunks: Buffer[] = [];
  for await (const chunk of stream) chunks.push(chunk as Buffer);
  expect(Buffer.concat(chunks).toString("utf8")).toBe(
    "\uFEFFZahlungsdatum;Einnahme/Ausgabe;Beschreibung;Beleg-Nr.;Betrag\r\n" +
      "03.02.2026;Einnahme;Honorar Februar;;3000,00\r\n" +
      "10.05.2026;Ausgabe;Laptop;;-1000,00\r\n" +
      "20.11.2026;Einnahme;Honorar November;;500,00\r\n",
  );
});

test("the whole case downloads as a JSON file with the same sums", async ({ page }) => {
  await calculatedCase(page);
  await openSummary(page);
  const shown = (await code(page))?.replace(" ", "");
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("link", { name: "Ganzen Steuerfall als Datei speichern (JSON)" }).click(),
  ]);
  expect(download.suggestedFilename()).toBe(`steuerfall-2026-${shown}.json`);
  const stream = await download.createReadStream();
  const chunks: Buffer[] = [];
  for await (const chunk of stream) chunks.push(chunk as Buffer);
  const file = JSON.parse(Buffer.concat(chunks).toString("utf8"));
  expect(file.format).toBe("steuerwork-case");
  expect(file.data_code).toBe(shown);
  expect(file.entries).toHaveLength(3);
  // 3,000 + 500 − 1,000 = 2,500.
  expect(file.result).toMatchObject({
    status: "calculated",
    receipts: { amount: "3500.00", count: 2 },
    expenses: { amount: "1000.00", count: 1 },
    profit: "2500.00",
  });
});

test("a case without a result says why and lists what is recorded", async ({ page }) => {
  await newCase(page);
  await enter(page, [["03.02.2026", "100", "Honorar"]]);
  await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name: "Übersicht" }).click();
  await openSummary(page);
  await expect(page.getByRole("heading", { name: "Noch kein Gewinn ermittelt" })).toBeVisible();
  await expect(page.getByText("16 Fragen im Steuerinterview sind noch nicht beantwortet.")).toBeVisible();
  await expect(page.getByRole("table", { name: "Einnahmen", exact: true }).getByRole("row", { name: /Summe der erfassten Einträge/ })).toContainText("100,00 €");
  await expect(page.getByText("Keine Ausgaben erfasst.")).toBeVisible();
  await expect(page.getByRole("heading", { name: "Rechenweg und Quellen" })).toHaveCount(0);
});

test("print leaves out navigation and controls but keeps the case", async ({ page }) => {
  const label = await calculatedCase(page);
  await openSummary(page);
  await page.emulateMedia({ media: "print", colorScheme: "dark" });
  for (const hidden of [
    page.getByRole("navigation", { name: "Hauptnavigation" }),
    page.getByRole("link", { name: "Zurück zur Übersicht" }),
    page.getByRole("button", { name: "Drucken oder als PDF speichern" }),
    page.getByRole("link", { name: "Zahlungen als Tabelle herunterladen (CSV)" }),
    page.getByRole("link", { name: "Ganzen Steuerfall als Datei speichern (JSON)" }),
    page.getByRole("link", { name: "Alle Steuerfälle" }),
  ]) {
    await expect(hidden).toBeHidden();
  }
  await expect(page.locator(".case-context")).toContainText(label);
  await expect(page.locator(".data-code")).toBeVisible();
  // Print is always light, whatever the theme on screen.
  const background = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  expect(background).toBe("rgb(255, 255, 255)");
});

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("a summary without and with a result passes axe", async ({ page }) => {
      await newCase(page);
      await openSummary(page);
      await expectNoAxeViolations(page);
      await page.getByRole("link", { name: "Zurück zur Übersicht" }).click();
      await answerFitting(page);
      await enter(page, [["03.02.2026", "3000", "Honorar"], ["10.05.2026", "-1000", "Laptop"]]);
      await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name: "Berechnung" }).click();
      await openSummary(page);
      await expectNoAxeViolations(page);
    });
  });
}

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  test("the page doesn't scroll sideways", async ({ page }) => {
    await calculatedCase(page);
    await openSummary(page);
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBe(0);
  });
});
