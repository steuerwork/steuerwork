// Receipts and expenses of a case.
//
// Every test creates its own case, since the test database outlives a run.

import type { Dialog, Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

/** Creates a case for 2026 and opens its receipts and expenses. */
async function openNewCase(page: Page) {
  const label = `Zahlungen ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
  await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
  await page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name: "Einnahmen und Ausgaben" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Einnahmen und Ausgaben");
  await expect(page.locator(".case-context")).toContainText(label);
}

type Kind = "Einnahme" | "Ausgabe";

/** The control of a cell in the table for new payments. */
const cell = (page: Page, column: string, row: number) =>
  page.getByRole("textbox", { name: `${column}, Zeile ${row}`, exact: true });

/** Fills a row; an Ausgabe gets a minus sign, as in the table. */
async function fillEntry(page: Page, kind: Kind, date: string, amount: string, description: string, row = 1) {
  await cell(page, "Zahlungsdatum", row).fill(date);
  await cell(page, "Betrag in Euro", row).fill(kind === "Ausgabe" ? `-${amount}` : amount);
  await cell(page, "Beschreibung", row).fill(description);
}

/** The rows of saved and cancelled payments, which link to their history. */
const savedRows = (page: Page) => page.locator("table.entry-table tbody tr:has(th a)");

/** The number of the first row for a new payment. */
const firstNewRow = async (page: Page) => (await savedRows(page).count()) + 1;

/** The link to the history of the saved payment with this description. */
const historyLink = (page: Page, description: string) =>
  savedRows(page).filter({ has: page.locator(`input[value="${description}"]`) }).getByRole("link");

/** Saves one payment through the first empty row of the table. */
async function addEntry(page: Page, kind: Kind, date: string, amount: string, description: string) {
  const row = await firstNewRow(page);
  await fillEntry(page, kind, date, amount, description, row);
  await page.getByRole("button", { name: "Zahlungen speichern" }).click();
  // Only the page after this save has one more saved row; the heading
  // alone may still be the previous save's.
  await expect(savedRows(page)).toHaveCount(row);
  await expect(page.getByRole("heading", { name: "1 neue Zahlung gespeichert" })).toBeVisible();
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

    await historyLink(page, "Honorar Projekt A").click();
    await page.getByRole("link", { name: "Korrigieren" }).click();
    await expect(page.getByRole("textbox", { name: "Betrag in Euro" })).toHaveValue("30.000,00");
    await page.getByRole("textbox", { name: "Betrag in Euro" }).fill("29.000");
    await page.getByRole("button", { name: "Korrektur speichern" }).click();

    const history = page.locator("table.history tbody tr");
    await expect(history).toHaveCount(2);
    await expect(history.nth(0)).toContainText("30.000,00 €");
    await expect(history.nth(1)).toContainText("Korrigiert");
    await expect(history.nth(1)).toContainText("29.000,00 €");

    await page.getByRole("link", { name: "Zurück zu Einnahmen und Ausgaben" }).click();
    await expect(savedRows(page)).toHaveCount(2);
    await expect(total(page, "Einnahmen")).toHaveText("29.000,00 € aus 1 Eintrag");
    await expect(cell(page, "Betrag in Euro", 2)).toHaveValue("29.000,00");
  });

  test("a cancelled entry stays listed but no longer counts", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Ausgabe", "02.01.2026", "49,90", "Fachbuch");
    await historyLink(page, "Fachbuch").click();
    await page.getByRole("link", { name: "Stornieren" }).click();
    await page.getByRole("button", { name: "Eintrag stornieren" }).click();

    await expect(page.getByRole("heading", { name: "Storniert" })).toBeVisible();
    await expect(page.getByRole("link", { name: "Korrigieren" })).toHaveCount(0);
    await page.getByRole("link", { name: "Zurück zu Einnahmen und Ausgaben" }).click();
    await expect(savedRows(page)).toHaveCount(1);
    await expect(page.locator(".row-cancelled")).toContainText("storniert");
    await expect(total(page, "Ausgaben")).toHaveText("0,00 € aus 0 Einträgen");
  });

  test("two entries are saved and added up", async ({ page }) => {
    await openNewCase(page);
    await expect(page.getByText("Noch keine Zahlung gespeichert.")).toBeVisible();

    await addEntry(page, "Einnahme", "15.03.2026", "30.000", "Honorar Projekt A");
    await addEntry(page, "Ausgabe", "01.02.2026", "6.000,00", "Software-Abonnement");

    await expect(savedRows(page)).toHaveCount(2);
    // Saved rows by payment date.
    await expect(cell(page, "Zahlungsdatum", 1)).toHaveValue("01.02.2026");
    await expect(cell(page, "Betrag in Euro", 1)).toHaveValue("-6.000,00");
    await expect(cell(page, "Beschreibung", 2)).toHaveValue("Honorar Projekt A");
    await expect(total(page, "Einnahmen")).toHaveText("30.000,00 € aus 1 Eintrag");
    await expect(total(page, "Ausgaben")).toHaveText("6.000,00 € aus 1 Eintrag");
  });
});

test.describe("the table without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("stores all filled rows at once, or none while one is wrong", async ({ page }) => {
    await openNewCase(page);
    await fillEntry(page, "Einnahme", "15.03.2026", "1200", "Honorar Projekt A", 1);
    await fillEntry(page, "Ausgabe", "1.2.2025", "49,90", "Software", 3);
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.locator(".error-summary")).toContainText("Zeile 3, Zahlungsdatum: Ein Zahlungsdatum im Jahr 2026 eingeben.");
    await expect(page.getByText("Noch keine Zahlung gespeichert.")).toBeVisible();
    await expect(cell(page, "Betrag in Euro", 1)).toHaveValue("1.200,00");

    // A short date is completed and stored in the same step.
    await cell(page, "Zahlungsdatum", 3).fill("1.2.26");
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.getByRole("heading", { name: "2 neue Zahlungen gespeichert" })).toBeVisible();
    await expect(cell(page, "Zahlungsdatum", 1)).toHaveValue("01.02.2026");
    await expect(savedRows(page)).toHaveCount(2);
    await expect(total(page, "Ausgaben")).toHaveText("49,90 € aus 1 Eintrag");
    await expect(cell(page, "Betrag in Euro", 1)).toHaveValue("-49,90");
    await expect(cell(page, "Beschreibung", 3)).toHaveValue("");
  });

  test("saved payments are corrected and cancelled in the table", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar");
    await addEntry(page, "Ausgabe", "01.02.2026", "49,90", "Software");
    // Row 1 is Software (earlier date), row 2 Honorar.
    await cell(page, "Betrag in Euro", 2).fill("1.100");
    await page.getByRole("checkbox", { name: "Stornieren, Zeile 1" }).check();
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.getByRole("heading", { name: "1 Korrektur und 1 Stornierung gespeichert" })).toBeVisible();
    await expect(total(page, "Einnahmen")).toHaveText("1.100,00 € aus 1 Eintrag");
    await expect(total(page, "Ausgaben")).toHaveText("0,00 € aus 0 Einträgen");
    await expect(page.locator(".row-cancelled")).toContainText("storniert");
    await expect(page.getByRole("checkbox", { name: "Stornieren, Zeile 1" })).toHaveCount(0);

    // Changing a row and ticking its Storno box at once is refused.
    await cell(page, "Betrag in Euro", 2).fill("1.200");
    await page.getByRole("checkbox", { name: "Stornieren, Zeile 2" }).check();
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.locator(".error-summary")).toContainText("Zeile 2: Entweder die Angaben ändern oder die Zahlung stornieren");
  });

  test("more rows keep what was typed", async ({ page }) => {
    await openNewCase(page);
    await fillEntry(page, "Ausgabe", "02.01.2026", "5", "Porto", 5);
    await page.getByRole("button", { name: "Weitere Zeilen" }).click();
    await expect(cell(page, "Beschreibung", 10)).toBeVisible();
    await expect(cell(page, "Beschreibung", 5)).toHaveValue("Porto");
    await fillEntry(page, "Einnahme", "03.01.2026", "10", "Erstattung", 10);
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.getByRole("heading", { name: "2 neue Zahlungen gespeichert" })).toBeVisible();
  });
});

test.describe("the table as a grid", () => {
  test.use({ viewport: { width: 1440, height: 1000 } });

  test("cells keep their size with errors, which show on focus", async ({ page }) => {
    await openNewCase(page);
    const date = cell(page, "Zahlungsdatum", 2);
    const before = (await date.boundingBox())!;
    await date.fill("31.4.");
    await cell(page, "Betrag in Euro", 2).fill("-12,5");
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(date).toHaveAttribute("aria-invalid", "true");
    // Up to Firefox's sub-pixel layout, which depends on the position.
    const after = (await date.boundingBox())!;
    expect(after.height).toBeCloseTo(before.height, 2);
    expect(after.width).toBeCloseTo(before.width, 2);

    const bubble = page.locator("#date-2-error");
    await page.mouse.move(0, 0);
    expect((await bubble.boundingBox())!.width).toBeLessThanOrEqual(1);
    await date.focus();
    await expect(bubble).toBeVisible();
    expect((await bubble.boundingBox())!.width).toBeGreaterThan(100);
    await expect(bubble).toContainText("Diesen Tag gibt es im Kalender nicht");
  });

  test("the table spans the content width at the remembered column widths", async ({ page, context, baseURL }) => {
    await openNewCase(page);
    const table = page.locator("table.entry-table");
    const area = page.locator(".sheet-scroll");
    const spans = async () => {
      const [tableBox, areaBox] = [(await table.boundingBox())!, (await area.boundingBox())!];
      expect(Math.abs(tableBox.width - areaBox.width)).toBeLessThanOrEqual(1);
    };
    await spans();
    const date = cell(page, "Zahlungsdatum", 1);
    expect(Math.abs((await date.boundingBox())!.width - 160)).toBeLessThanOrEqual(2);

    await context.addCookies([{ name: "entry-column-widths", value: "136.240.136", url: baseURL! }]);
    await page.reload();
    await spans();
    expect(Math.abs((await date.boundingBox())!.width - 240)).toBeLessThanOrEqual(2);
  });

  test("an earlier version's widths don't make the table wider than the content", async ({ page, context, baseURL }) => {
    await context.addCookies([{ name: "entry-columns", value: "180.160.160.440", url: baseURL! }]);
    await openNewCase(page);
    const [tableBox, areaBox] = [(await page.locator("table.entry-table").boundingBox())!, (await page.locator(".sheet-scroll").boundingBox())!];
    expect(Math.abs(tableBox.width - areaBox.width)).toBeLessThanOrEqual(1);
    await expect.poll(async () => (await context.cookies()).some((cookie) => cookie.name === "entry-columns")).toBe(false);
  });

  test("the column lines don't make the table scroll", async ({ page }) => {
    await openNewCase(page);
    await expect(page.locator(".col-separator")).toHaveCount(4);
    const [scrollHeight, clientHeight, scrollWidth, clientWidth] = await page
      .locator(".sheet-scroll")
      .evaluate((element) => [element.scrollHeight, element.clientHeight, element.scrollWidth, element.clientWidth]);
    expect(scrollHeight).toBeLessThanOrEqual(clientHeight);
    expect(scrollWidth).toBeLessThanOrEqual(clientWidth);
  });

  /** Drags a column line by `dx` pixels. */
  async function drag(page: Page, name: string, dx: number) {
    const line = page.getByRole("separator", { name });
    await line.scrollIntoViewIfNeeded();
    const box = (await line.boundingBox())!;
    const [x, y] = [box.x + box.width / 2, box.y + 20];
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + dx, y, { steps: 6 });
    await page.mouse.up();
  }

  test("dragging a column line moves width between its neighbours and is remembered", async ({ page }) => {
    await openNewCase(page);
    const table = page.locator("table.entry-table");
    const width = async (column: string) => (await cell(page, column, 1).boundingBox())!.width;
    const tableBefore = (await table.boundingBox())!.width;
    const [date, amount, reference] = [await width("Zahlungsdatum"), await width("Betrag in Euro"), await width("Beleg-Nr.")];

    await drag(page, "Grenze zwischen Zahlungsdatum und Betrag", 40);
    expect(await width("Zahlungsdatum")).toBeGreaterThan(date + 30);
    expect(await width("Betrag in Euro")).toBeLessThan(amount - 30);
    expect(Math.abs((await width("Beleg-Nr.")) - reference)).toBeLessThanOrEqual(1);
    expect(Math.abs((await table.boundingBox())!.width - tableBefore)).toBeLessThanOrEqual(1);

    const dragged = await width("Zahlungsdatum");
    await page.reload();
    expect(Math.abs((await width("Zahlungsdatum")) - dragged)).toBeLessThanOrEqual(2);
  });

  test("the right edge widens Beschreibung beyond the content, and no narrower than it", async ({ page }) => {
    await openNewCase(page);
    const table = page.locator("table.entry-table");
    const area = page.locator(".sheet-scroll");
    const areaWidth = (await area.boundingBox())!.width;

    await drag(page, "Rechter Rand von Beschreibung", 300);
    await expect(area).toHaveClass(/is-wide/);
    expect((await table.boundingBox())!.width).toBeGreaterThan(areaWidth + 250);
    const scrolls = await area.evaluate((element) => element.scrollWidth > element.clientWidth);
    expect(scrolls).toBe(true);
    await page.reload();
    expect((await table.boundingBox())!.width).toBeGreaterThan(areaWidth + 250);

    await drag(page, "Rechter Rand von Beschreibung", -2000);
    await expect(area).not.toHaveClass(/is-wide/);
    expect(Math.abs((await table.boundingBox())!.width - areaWidth)).toBeLessThanOrEqual(1);
  });

  test("the header row stays at the top of the window while the rows scroll", async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 400 });
    await openNewCase(page);
    const header = page.locator("table.entry-table thead th").nth(2);
    const rows = page.locator("table.entry-table tbody tr");
    await page.getByRole("button", { name: "Weitere Zeilen" }).click();
    await expect(rows).toHaveCount(10);
    // Scroll so the table starts above the window.
    await rows.nth(6).scrollIntoViewIfNeeded();
    await page.evaluate(() => scrollBy(0, 150));
    const top = async () => (await header.boundingBox())!.y;
    await expect.poll(top).toBeLessThanOrEqual(1);
    expect(await top()).toBeGreaterThanOrEqual(-1);

    // Also when the table scrolls sideways in its own area.
    await drag(page, "Rechter Rand von Beschreibung", 400);
    await page.evaluate(() => scrollBy(0, 1));
    await rows.nth(6).scrollIntoViewIfNeeded();
    await page.evaluate(() => scrollBy(0, 150));
    await expect.poll(top).toBeLessThanOrEqual(1);
    expect(await top()).toBeGreaterThanOrEqual(-1);
  });

  test("a focused column line moves with the arrow keys", async ({ page }) => {
    await openNewCase(page);
    const line = page.getByRole("separator", { name: "Grenze zwischen Beleg-Nr. und Zahlungsdatum" });
    await expect(line).toHaveAttribute("aria-valuenow", "136");
    await line.focus();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    await expect(line).toHaveAttribute("aria-valuetext", "Beleg-Nr. 152 Pixel, Zahlungsdatum 144 Pixel breit");
    await page.keyboard.press("Home");
    await expect(line).toHaveAttribute("aria-valuenow", "64");
    await page.keyboard.press("End");
    await expect(line).toHaveAttribute("aria-valuetext", "Beleg-Nr. 232 Pixel, Zahlungsdatum 64 Pixel breit");

    const edge = page.getByRole("separator", { name: "Rechter Rand von Beschreibung" });
    const before = Number(await edge.getAttribute("aria-valuenow"));
    await edge.focus();
    await page.keyboard.press("Shift+ArrowRight");
    await expect(edge).toHaveAttribute("aria-valuenow", String(before + 40));
  });
});

test.describe("values on leaving a cell", () => {
  test("dates and amounts take their usual form at once", async ({ page }) => {
    await openNewCase(page);
    const date = cell(page, "Zahlungsdatum", 1);
    const amount = cell(page, "Betrag in Euro", 1);
    await date.fill("1.1.26");
    await amount.focus();
    await expect(date).toHaveValue("01.01.2026");
    await amount.fill("-1234,5");
    await cell(page, "Beschreibung", 1).focus();
    await expect(amount).toHaveValue("-1.234,50");
    // What doesn't read stays as typed, for saving to explain.
    await date.fill("31.4.");
    await amount.focus();
    await expect(date).toHaveValue("31.4.");
  });

  test("the rules match the server's", async ({ page }) => {
    await openNewCase(page);
    const results = await page.evaluate(async () => {
      const values = (await import("/static/js/entry-table.js")) as {
        normaliseDate: (text: string, year: number) => string | null;
        normaliseAmount: (text: string) => string | null;
      };
      const dates = ["15.3.", "5.03.", "1.1.26", "31.12.25", "2026-02-01", "29.2.", "29.2.28", "31.4.", "15.1", "15.1.2", "1.1.026", "x"];
      const amounts = ["15", "1234", "1.234,5", "15.50", "0.99", "1.500", "15.505", "1 200,50", "1\u00a0234\u202f567,89 €", "15,-", "1.500,--", "-49,9", "+1 200", "12 50", "1 200.50", "1.234.50", "--5", "-", "1,234", "1000000000", "-0", "€ 12,50"];
      return {
        dates: dates.map((text) => values.normaliseDate(text, 2026)),
        amounts: amounts.map((text) => values.normaliseAmount(text)),
      };
    });
    expect(results.dates).toEqual([
      "15.03.2026", "05.03.2026", "01.01.2026", "31.12.2025", "01.02.2026", null, "29.02.2028", null, null, null, null, null,
    ]);
    expect(results.amounts).toEqual([
      "15,00", "1.234,00", "1.234,50", "15,50", "0,99", "1.500,00", "15.505,00", "1.200,50", "1.234.567,89", "15,00", "1.500,00",
      "-49,90", "1.200,00", null, null, null, null, null, null, null, "0,00", "12,50",
    ]);
  });

  test("the checks find what the server finds", async ({ page }) => {
    await openNewCase(page);
    // The same cases as the server's test of the table's checks
    // (src/web/entry_table.rs), which also checks the messages.
    const cases: [string, string, string | null][] = [
      ["date", "31.4.", "date-no-such-day"],
      ["date", "29.02.2026", "date-no-such-day"],
      ["date", "15.13.2026", "date-no-such-day"],
      ["date", "0.1.", "date-no-such-day"],
      ["date", "15.3.2025", "date-other-year"],
      ["date", "1.1.27", "date-other-year"],
      ["date", "2025-12-31", "date-other-year"],
      ["date", "15.1", "date-format"],
      ["date", "15/03/2026", "date-format"],
      ["date", "2026-3-15", "date-format"],
      ["date", "15.3.026", "date-format"],
      ["date", "morgen", "date-format"],
      ["date", "15.3.", null],
      ["date", "15.03.26", null],
      ["date", " 2026-03-15 ", null],
      ["amount", "1,234", "amount-format"],
      ["amount", "12 50", "amount-format"],
      ["amount", "1.234.50", "amount-format"],
      ["amount", "--5", "amount-format"],
      ["amount", "- 5", null],
      ["amount", "5-", "amount-format"],
      ["amount", "12,", "amount-format"],
      ["amount", "12,50€€", null],
      ["amount", "zwölf", "amount-format"],
      ["amount", "0", "amount-zero"],
      ["amount", "-0,00", "amount-zero"],
      ["amount", "00000000000000000000000", "amount-zero"],
      ["amount", "1000000000", "amount-too-large"],
      ["amount", "-99999999999999999999", "amount-too-large"],
      ["amount", "999.999.999,99", null],
      ["amount", "0000999999999", null],
      ["amount", "-49,9", null],
      ["amount", "15.50", null],
      ["amount", "1 200,50 €", null],
      ["amount", "15,-", null],
      ["reference", "RE\u{85}1", "reference-control"],
      ["reference", "RE-1\u{85}", null],
      ["reference", "ÄÖÜäöüß-RE-2026-0001-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", "reference-too-long"],
      ["reference", "ÄÖÜäöüß-RE-2026-0001-xxxxxxxxxxxxxxxxxxxxxxxxxxxxx", null],
      ["description", "", null],
      ["description", "ä".repeat(301), "description-too-long"],
      ["description", "ä".repeat(300), null],
      // An empty cell has no message until saving.
      ["date", "", null],
      ["amount", " ", null],
    ];
    const found = await page.evaluate(async (all) => {
      const sheet = (await import("/static/js/entry-table.js")) as {
        cellProblem: (name: string, text: string, year: number) => string | null;
      };
      return all.map(([name, text]) => sheet.cellProblem(name, text, 2026));
    }, cases);
    expect(found).toEqual(cases.map(([, , problem]) => problem));
  });

  test("a wrong value is marked once its cell is left, and the mark goes once it is right", async ({ page }) => {
    await openNewCase(page);
    const amount = cell(page, "Betrag in Euro", 1);
    const message = page.locator("#amount-1-error");
    await amount.fill("1,234");
    // Never while typing.
    await expect(amount).not.toHaveAttribute("aria-invalid");
    await cell(page, "Beschreibung", 1).focus();
    await expect(amount).toHaveAttribute("aria-invalid", "true");
    await expect(amount).toHaveAttribute("aria-describedby", "help-amount amount-1-error");
    await expect(message).toHaveText("Betrag wie 1.234,50 eingeben, mit Minus davor für eine Ausgabe, zum Beispiel -49,90.");
    await expect(page.locator("#sheet-status")).toHaveText(
      "Zeile 1, Betrag: Betrag wie 1.234,50 eingeben, mit Minus davor für eine Ausgabe, zum Beispiel -49,90.",
    );
    await amount.fill("0");
    await cell(page, "Beschreibung", 1).focus();
    await expect(message).toHaveText("Ein Betrag von 0,00 € ist keine Zahlung.");

    await amount.fill("12,5");
    await cell(page, "Beschreibung", 1).focus();
    await expect(amount).toHaveValue("12,50");
    await expect(amount).not.toHaveAttribute("aria-invalid");
    await expect(amount).toHaveAttribute("aria-describedby", "help-amount");
    await expect(message).toHaveCount(0);
    await expect(page.locator("td.cell-invalid")).toHaveCount(0);

    // A cell only passed through keeps quiet, even if empty.
    await cell(page, "Zahlungsdatum", 1).focus();
    await cell(page, "Beschreibung", 1).focus();
    await expect(cell(page, "Zahlungsdatum", 1)).not.toHaveAttribute("aria-invalid");

    await cell(page, "Zahlungsdatum", 1).fill("1.1.25");
    await amount.focus();
    await expect(page.locator("#date-1-error")).toHaveText(
      "Ein Zahlungsdatum im Jahr 2026 eingeben. Zahlungen aus anderen Jahren gehören nicht in diesen Steuerfall.",
    );
  });

  test("after saving, a corrected cell leaves the error summary", async ({ page }) => {
    await openNewCase(page);
    await fillEntry(page, "Ausgabe", "31.4.", "12,5", "Porto");
    await fillEntry(page, "Einnahme", "1.5.", "100", "", 2);
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    const summary = page.locator(".error-summary li");
    await expect(summary).toHaveCount(2);
    await cell(page, "Zahlungsdatum", 1).fill("30.4.");
    await cell(page, "Betrag in Euro", 1).focus();
    await expect(cell(page, "Zahlungsdatum", 1)).not.toHaveAttribute("aria-invalid");
    await expect(summary).toHaveCount(1);
    // A Beleg-Nr. may stand in for the Beschreibung.
    await cell(page, "Beleg-Nr.", 2).fill("RE-7");
    await cell(page, "Zahlungsdatum", 2).focus();
    await expect(cell(page, "Beschreibung", 2)).not.toHaveAttribute("aria-invalid");
    await expect(summary).toHaveCount(0);
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.getByRole("heading", { name: "2 neue Zahlungen gespeichert" })).toBeVisible();
  });

  test("pasted, undone and redone values are checked too", async ({ page }) => {
    await openNewCase(page);
    const amount = cell(page, "Betrag in Euro", 1);
    await page.evaluate(() => {
      const field = document.createElement("textarea");
      field.id = "clip";
      field.value = "0\tPorto";
      document.body.append(field);
      field.select();
    });
    await page.keyboard.press("ControlOrMeta+c");
    await page.evaluate(() => document.getElementById("clip")?.remove());
    await amount.focus();
    await page.keyboard.press("ControlOrMeta+v");
    await expect(amount).toHaveAttribute("aria-invalid", "true");
    await page.keyboard.press("ControlOrMeta+z");
    await expect(amount).toHaveValue("");
    await expect(amount).not.toHaveAttribute("aria-invalid");
    await page.keyboard.press("ControlOrMeta+y");
    await expect(amount).toHaveAttribute("aria-invalid", "true");
  });
});

test.describe("the calendar", () => {
  test.use({ viewport: { width: 1440, height: 1000 } });

  /** Chooses a day in the browser's picker, as the picker itself would. */
  const choose = (page: Page, day: string) =>
    page.locator("table.entry-table .date-picker").evaluate((picker: HTMLInputElement, value) => {
      picker.value = value;
      picker.dispatchEvent(new Event("change", { bubbles: true }));
    }, day);

  test("the button opens the picker at the cell's date and writes the chosen day back", async ({ page }) => {
    await openNewCase(page);
    const date = cell(page, "Zahlungsdatum", 2);
    await date.fill("15.3.");
    await page.getByRole("button", { name: "Kalender öffnen, Zeile 2" }).click();
    const picker = page.locator("#row-2 .date-picker");
    await expect(picker).toHaveValue("2026-03-15");
    await expect(picker).toHaveAttribute("min", "2026-01-01");
    await expect(picker).toHaveAttribute("max", "2026-12-31");
    await choose(page, "2026-04-30");
    await expect(date).toHaveValue("30.04.2026");
    await expect(date).toBeFocused();
    // Selected again, not typed into, so the grid's keys apply.
    await expect(page.locator("table.entry-table")).not.toHaveAttribute("data-editing");
    // Typing and choosing are a step each. (The toolbar, since Chromium's
    // picker stays open here, where no real day was clicked.)
    const undo = page.getByRole("button", { name: "Rückgängig" });
    await undo.click();
    await expect(date).toHaveValue("15.03.2026");
    await undo.click();
    await expect(date).toHaveValue("");
  });

  test("Alt+Down opens it from the keyboard; Tab passes the button by", async ({ page }) => {
    await openNewCase(page);
    await cell(page, "Beleg-Nr.", 1).focus();
    await page.keyboard.press("Tab");
    await expect(cell(page, "Zahlungsdatum", 1)).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(cell(page, "Betrag in Euro", 1)).toBeFocused();
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Alt+ArrowDown");
    await expect(page.locator("#row-1 .date-picker")).toHaveValue("");
    await choose(page, "2026-01-02");
    await expect(cell(page, "Zahlungsdatum", 1)).toHaveValue("02.01.2026");
  });

  test("rows added later have a calendar too, named after their row", async ({ page }) => {
    await openNewCase(page);
    await cell(page, "Zahlungsdatum", 1).focus();
    await page.getByRole("button", { name: "Zeile einfügen" }).click();
    await expect(page.getByRole("button", { name: /^Kalender öffnen, Zeile \d+$/ })).toHaveCount(6);
    await expect(page.getByRole("button", { name: "Kalender öffnen, Zeile 6" })).toHaveAttribute("tabindex", "-1");
    await page.getByRole("button", { name: "Kalender öffnen, Zeile 2" }).click();
    await choose(page, "2026-07-01");
    await expect(cell(page, "Zahlungsdatum", 2)).toHaveValue("01.07.2026");
  });
});

test.describe("column lines without JavaScript", () => {
  test.use({ javaScriptEnabled: false });

  test("the table keeps the rendered widths and shows no movable lines or keys", async ({ page }) => {
    await openNewCase(page);
    await expect(page.locator(".col-separator")).toHaveCount(0);
    await expect(page.locator("summary", { hasText: "Tastatur" })).toBeHidden();
    await expect(page.locator("table.entry-table")).not.toHaveAttribute("role", "grid");
    await expect(page.locator("table.entry-table col").nth(1)).toHaveAttribute("width", "136");
    await expect(page.locator(".date-button")).toHaveCount(0);
  });
});

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("entry page, correction and cancellation pass axe", async ({ page }) => {
      await openNewCase(page);
      await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar");
      await historyLink(page, "Honorar").click();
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
      await page.locator("summary", { hasText: "Tastatur" }).click();
      await expect(page.getByText("ersetzt den Inhalt der Zelle")).toBeVisible();
      await expectNoAxeViolations(page);
      await cell(page, "Zahlungsdatum", 1).focus();
      await page.keyboard.press("Shift+ArrowDown");
      await page.keyboard.press("Shift+ArrowRight");
      await expect(page.locator("table.entry-table [aria-selected='true']")).toHaveCount(4);
      await expectNoAxeViolations(page);
      await page.getByRole("button", { name: "Zeile einfügen" }).click();
      await expect(page.getByRole("button", { name: "Rückgängig" })).toHaveAttribute("aria-disabled", "false");
      await expectNoAxeViolations(page);

      await cell(page, "Betrag in Euro", 2).fill("12,505");
      await page.getByRole("button", { name: "Zahlungen speichern" }).click();
      await expect(page).toHaveTitle(/^Fehler: /);
      const summary = page.locator(".error-summary");
      await expect(summary).toBeFocused();
      await expect(summary.getByRole("link")).toHaveCount(3);
      await expectNoAxeViolations(page);

      const amount = cell(page, "Betrag in Euro", 2);
      await expect(amount).toHaveValue("12,505");
      await expect(amount).toHaveAccessibleDescription(/Betrag wie 1\.234,50 eingeben/);
      await expect(amount).toHaveAccessibleDescription(/bezahltes mit Minus davor/);
      await summary.getByRole("link", { name: /Zeile 2, Betrag: Betrag wie 1\.234,50/ }).click();
      await expect(amount).toBeFocused();

      await fillEntry(page, "Einnahme", "15.03.2026", "12,50", "Honorar", 2);
      await page.getByRole("button", { name: "Zahlungen speichern" }).click();
      await expect(savedRows(page)).toHaveCount(1);
      await expectNoAxeViolations(page);
    });
  });
}

test("a double click on save stores the entry once", async ({ page }) => {
  await openNewCase(page);
  await fillEntry(page, "Ausgabe", "02.01.2026", "49,90", "Fachbuch");
  await page.getByRole("button", { name: "Zahlungen speichern" }).dblclick();
  await expect(page.getByRole("heading", { name: "1 neue Zahlung gespeichert" })).toBeVisible();
  await expect(savedRows(page)).toHaveCount(1);
  await expect(total(page, "Ausgaben")).toHaveText("49,90 € aus 1 Eintrag");
});

test("the keyboard alone adds an entry", async ({ page }) => {
  await openNewCase(page);
  await page.getByRole("link", { name: "Zahlungen eintragen" }).focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/#payments-title$/);
  await cell(page, "Beleg-Nr.", 1).focus();
  await page.keyboard.type("RE-7");
  await page.keyboard.press("Tab");
  await expect(cell(page, "Zahlungsdatum", 1)).toBeFocused();
  await page.keyboard.type("15.03.2026");
  await page.keyboard.press("Tab");
  await page.keyboard.type("100");
  await page.keyboard.press("Tab");
  await page.keyboard.type("Honorar");
  await page.keyboard.press("Tab");
  await expect(cell(page, "Beleg-Nr.", 2)).toBeFocused();
  // In the grid Enter edits rather than saves; after the last cell Tab
  // leads to the button that does.
  await page.keyboard.press("Enter");
  await expect(savedRows(page)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+End");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Zahlungen speichern" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(savedRows(page)).toHaveCount(1);
});

test.describe("moving between cells", () => {
  /** The element in the table that Tab reaches. */
  const tabStops = (page: Page) => page.locator("table.entry-table tbody [tabindex='0']");

  test("the table is a grid with a single tab stop", async ({ page }) => {
    await openNewCase(page);
    const grid = page.getByRole("grid", { name: "Zahlungen, eine Zeile je Zahlung" });
    await expect(grid).toBeVisible();
    await expect(grid).toHaveAccessibleDescription(/^Pfeiltasten wechseln die Zelle.*„Tastatur“/);
    await expect(tabStops(page)).toHaveCount(1);
    await expect(tabStops(page)).toHaveAttribute("aria-label", "Beleg-Nr., Zeile 1");

    await cell(page, "Betrag in Euro", 2).focus();
    await expect(tabStops(page)).toHaveCount(1);
    await expect(tabStops(page)).toHaveAttribute("aria-label", "Betrag in Euro, Zeile 2");
    // Back into the table from the button below lands on the cell last used.
    await page.getByRole("button", { name: "Zahlungen speichern" }).focus();
    await page.keyboard.press("Shift+Tab");
    await expect(cell(page, "Betrag in Euro", 2)).toBeFocused();
  });

  test("the keys are folded away under „Tastatur“", async ({ page }) => {
    await openNewCase(page);
    const keys = page.locator("summary", { hasText: "Tastatur" });
    const list = page.getByText("ersetzt den Inhalt der Zelle");
    await expect(keys).toBeVisible();
    await expect(list).toBeHidden();
    await keys.focus();
    await page.keyboard.press("Enter");
    await expect(list).toBeVisible();
    // It comes right before the table, whose column headers Tab reaches next.
    await page.keyboard.press("Tab");
    await expect(page.locator("thead th").nth(1).getByRole("link", { name: "Erklärung" })).toBeFocused();
  });

  test("arrow keys, Home and End move between cells", async ({ page }) => {
    await openNewCase(page);
    await cell(page, "Zahlungsdatum", 1).focus();
    await page.keyboard.press("ArrowRight");
    await expect(cell(page, "Betrag in Euro", 1)).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowDown");
    await expect(cell(page, "Betrag in Euro", 3)).toBeFocused();
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.press("ArrowUp");
    await expect(cell(page, "Zahlungsdatum", 2)).toBeFocused();
    await page.keyboard.press("End");
    await expect(page.locator("#row-2 td").last()).toBeFocused();
    await page.keyboard.press("Home");
    await expect(page.locator("#row-2 th")).toBeFocused();
    await page.keyboard.press("ArrowRight");
    await expect(cell(page, "Beleg-Nr.", 2)).toBeFocused();
    await page.keyboard.press("Control+Home");
    await expect(page.locator("#row-1 th")).toBeFocused();
  });

  test("typing replaces a value, F2 edits it, Escape puts it back", async ({ page }) => {
    await openNewCase(page);
    const description = cell(page, "Beschreibung", 1);
    await description.fill("Honorar");
    await cell(page, "Betrag in Euro", 1).focus();

    // Selected: typing replaces, and the arrow keys still move.
    await page.keyboard.press("ArrowRight");
    await page.keyboard.type("Miete");
    await expect(description).toHaveValue("Miete");
    await page.keyboard.press("Escape");
    await expect(description).toHaveValue("Honorar");

    // Edited in place: the caret moves inside the value, Enter takes it
    // and selects the cell below without saving.
    await page.keyboard.press("F2");
    await page.keyboard.press("ArrowLeft");
    await page.keyboard.type("s");
    await expect(description).toBeFocused();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.type(" Januar");
    await expect(description).toHaveValue("Honorasr Januar");
    await page.keyboard.press("Enter");
    await expect(cell(page, "Beschreibung", 2)).toBeFocused();
    await expect(savedRows(page)).toHaveCount(0);

    // Enter on a selected cell edits it too.
    await page.keyboard.press("Shift+Enter");
    await expect(description).toBeFocused();
    await page.keyboard.press("Enter");
    await page.keyboard.type("r");
    await expect(description).toHaveValue("Honorasr Januarr");
    await page.keyboard.press("Escape");
    await expect(description).toHaveValue("Honorasr Januar");
  });

  test("dates typed short are completed when the arrow keys leave the cell", async ({ page }) => {
    await openNewCase(page);
    const date = cell(page, "Zahlungsdatum", 1);
    await date.focus();
    await page.keyboard.type("3.2.");
    await page.keyboard.press("ArrowDown");
    await expect(cell(page, "Zahlungsdatum", 2)).toBeFocused();
    await expect(date).toHaveValue("03.02.2026");
  });
});

test.describe("selecting cells", () => {
  const selected = (page: Page) => page.locator("table.entry-table [aria-selected='true']");
  const status = (page: Page) => page.locator("#sheet-status");

  test("Shift and the arrow keys select a range, which is announced", async ({ page }) => {
    await openNewCase(page);
    await expect(page.getByRole("grid")).toHaveAttribute("aria-multiselectable", "true");
    await cell(page, "Zahlungsdatum", 2).focus();
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press("Shift+ArrowDown");
    await expect(selected(page)).toHaveCount(6);
    // The active cell keeps focus; the range is announced once it rests.
    await expect(cell(page, "Zahlungsdatum", 2)).toBeFocused();
    await expect(status(page)).toHaveText("Spalten Zahlungsdatum bis Betrag, Zeilen 2 bis 4 ausgewählt");
    // Never beyond the value columns.
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("Shift+ArrowRight");
    await expect(selected(page)).toHaveCount(9);
    await expect(page.locator("#row-2 td").last()).not.toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("Shift+ArrowUp");
    await page.keyboard.press("Shift+ArrowUp");
    await expect(status(page)).toHaveText("Spalten Zahlungsdatum bis Beschreibung, Zeile 2 ausgewählt");
    // A plain move ends it.
    await page.keyboard.press("ArrowDown");
    await expect(cell(page, "Zahlungsdatum", 3)).toBeFocused();
    await expect(selected(page)).toHaveCount(0);
    await expect(status(page)).toHaveText("");
  });

  test("Shift+Space selects rows, Ctrl+Space columns, Shift+click extends", async ({ page }) => {
    await openNewCase(page);
    const rows = await page.locator("table.entry-table tbody tr").count();
    await cell(page, "Betrag in Euro", 2).focus();
    await page.keyboard.press("Shift+Space");
    await expect(selected(page)).toHaveCount(4);
    await expect(status(page)).toHaveText("Zeile 2 ausgewählt");
    await expect(cell(page, "Betrag in Euro", 2)).toHaveValue("");
    await page.keyboard.press("Shift+ArrowDown");
    await expect(status(page)).toHaveText("Zeilen 2 bis 3 ausgewählt");
    await page.keyboard.press("Control+Space");
    await expect(selected(page)).toHaveCount(4 * rows);
    await expect(status(page)).toHaveText("Alle Zeilen ausgewählt");

    await cell(page, "Beleg-Nr.", 1).click();
    await expect(selected(page)).toHaveCount(0);
    await cell(page, "Zahlungsdatum", 3).click({ modifiers: ["Shift"] });
    await expect(cell(page, "Beleg-Nr.", 1)).toBeFocused();
    await expect(selected(page)).toHaveCount(6);
    await expect(status(page)).toHaveText("Spalten Beleg-Nr. bis Zahlungsdatum, Zeilen 1 bis 3 ausgewählt");
  });

  test("copying puts the selected values on the clipboard as text and as a table", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar <A> & \"B\"");
    await cell(page, "Beleg-Nr.", 2).fill("RE\t7");
    await cell(page, "Zahlungsdatum", 1).focus();
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("Shift+ArrowRight");
    await page.keyboard.press("Shift+ArrowDown");
    /** Presses Ctrl+C and returns what the page put on the clipboard. */
    const copy = async () => {
      // Read during the event, after the page's handler, so no clipboard
      // permission is needed.
      await page.evaluate(() => {
        addEventListener(
          "copy",
          (event) => {
            const data = event.clipboardData!;
            document.body.dataset["copied"] = JSON.stringify([data.getData("text/plain"), data.getData("text/html")]);
          },
          { once: true },
        );
      });
      await page.keyboard.press("ControlOrMeta+c");
      const [text, html] = JSON.parse((await page.locator("body").getAttribute("data-copied"))!) as [string, string];
      return { text, html };
    };
    const copied = await copy();
    expect(copied.text).toBe('15.03.2026\t1.000,00\t"Honorar <A> & ""B"""\r\n\t\t');
    expect(copied.html).toBe(
      "<table><tbody><tr><td>15.03.2026</td><td>1.000,00</td><td>Honorar &lt;A&gt; &amp; &quot;B&quot;</td></tr>" +
        "<tr><td></td><td></td><td></td></tr></tbody></table>",
    );
    await expect(page.locator("#sheet-status")).toHaveText("6 Zellen kopiert");

    // A single selected cell copies its value; a tab in it is quoted.
    await cell(page, "Beleg-Nr.", 2).focus();
    expect((await copy()).text).toBe('"RE\t7"');
  });

  test("a click on a heading or row number selects its column or row; their links still lead on", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar");
    const rows = await page.locator("table.entry-table tbody tr").count();
    const heading = page.locator("table.entry-table thead th").nth(3);
    await heading.click({ position: { x: 8, y: 8 } });
    await expect(selected(page)).toHaveCount(rows);
    await expect(status(page)).toHaveText("Spalte Betrag ausgewählt");
    await expect(cell(page, "Betrag in Euro", 1)).toBeFocused();
    await page.locator("table.entry-table thead th").nth(4).click({ position: { x: 8, y: 8 }, modifiers: ["Shift"] });
    await expect(status(page)).toHaveText("Spalten Betrag bis Beschreibung ausgewählt");

    await page.locator("#row-3 th").click();
    await expect(cell(page, "Beleg-Nr.", 3)).toBeFocused();
    await expect(status(page)).toHaveText("Zeile 3 ausgewählt");
    await page.locator("#row-1 th").click({ position: { x: 4, y: 4 }, modifiers: ["Shift"] });
    await expect(status(page)).toHaveText("Zeilen 1 bis 3 ausgewählt");

    await heading.getByRole("link", { name: "Erklärung" }).click();
    await expect(page).toHaveURL(/#help-amount$/);
    await page.locator("#row-1 th").getByRole("link", { name: "Verlauf" }).click();
    await expect(page.getByRole("heading", { level: 1 })).not.toHaveText("Einnahmen und Ausgaben");
  });
});

test.describe("pasting cells", () => {
  const selected = (page: Page) => page.locator("table.entry-table [aria-selected='true']");
  const status = (page: Page) => page.locator("#sheet-status");

  /** Puts text on the clipboard by copying it from a field of its own. */
  async function clip(page: Page, text: string) {
    await page.evaluate((value) => {
      const field = document.createElement("textarea");
      field.id = "clip";
      field.value = value;
      document.body.append(field);
      field.select();
    }, text);
    await page.keyboard.press("ControlOrMeta+c");
    await page.evaluate(() => document.getElementById("clip")?.remove());
  }

  test("tab-separated text reads as spreadsheets write it", async ({ page }) => {
    await openNewCase(page);
    const results = await page.evaluate(async () => {
      const sheet = (await import("/static/js/entry-table.js")) as {
        fromTsv: (text: string) => string[][];
        toTsv: (rows: string[][]) => string;
      };
      const texts = ["a\tb\r\nc\td\r\n", '"x\ty"\t"er sagte ""ja"""\n', '"zwei\nZeilen"\tb', "a\n\nb", "a\r", "", "\t"];
      const rows = [["a", "b"], ["x\ty", 'er sagte "ja"'], ["zwei\nZeilen", ""]];
      return { read: texts.map(sheet.fromTsv), back: sheet.fromTsv(sheet.toTsv(rows)) };
    });
    expect(results.read).toEqual([
      [["a", "b"], ["c", "d"]],
      [["x\ty", 'er sagte "ja"']],
      [["zwei\nZeilen", "b"]],
      [["a"], [""], ["b"]],
      [["a"]],
      [],
      [["", ""]],
    ]);
    expect(results.back).toEqual([["a", "b"], ["x\ty", 'er sagte "ja"'], ["zwei\nZeilen", ""]]);
  });

  test("pasted rows fill the cells from the active one, in their usual form, and are saved", async ({ page }) => {
    await openNewCase(page);
    await clip(page, "15.3.\t1200\tHonorar\r\n1.4.26\t-49,9\tSoftware\r\n");
    await cell(page, "Zahlungsdatum", 1).focus();
    await page.keyboard.press("ControlOrMeta+v");
    await expect(cell(page, "Zahlungsdatum", 1)).toHaveValue("15.03.2026");
    await expect(cell(page, "Betrag in Euro", 1)).toHaveValue("1.200,00");
    await expect(cell(page, "Beschreibung", 2)).toHaveValue("Software");
    await expect(cell(page, "Betrag in Euro", 2)).toHaveValue("-49,90");
    await expect(cell(page, "Beleg-Nr.", 1)).toHaveValue("");
    // What was pasted stays selected, and is announced.
    await expect(selected(page)).toHaveCount(6);
    await expect(cell(page, "Zahlungsdatum", 1)).toBeFocused();
    await expect(status(page)).toHaveText("6 Zellen eingefügt");
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.getByRole("heading", { name: "2 neue Zahlungen gespeichert" })).toBeVisible();
  });

  test("rows are added when the values run past the last row", async ({ page }) => {
    await openNewCase(page);
    const rows = page.locator("table.entry-table tbody tr");
    const count = await rows.count();
    const lines = Array.from({ length: count + 2 }, (_, index) => `${index + 1}.2.\t-${index + 1}\tPosten ${index + 1}`);
    await clip(page, lines.join("\n"));
    await cell(page, "Zahlungsdatum", 2).focus();
    await page.keyboard.press("ControlOrMeta+v");
    await expect(rows).toHaveCount(count + 3);
    await expect(status(page)).toHaveText(`${3 * (count + 2)} Zellen eingefügt, 3 Zeilen angefügt`);
    const last = count + 3;
    await expect(cell(page, "Beschreibung", last)).toHaveValue(`Posten ${count + 2}`);
    await expect(page.locator(`#row-${last} th`)).toContainText(String(last));
    // New rows work like the others: arrows reach them, ids are unique.
    await cell(page, "Beschreibung", last - 1).focus();
    await page.keyboard.press("ArrowDown");
    await expect(cell(page, "Beschreibung", last)).toBeFocused();
    const ids = await page.locator("input[name='entry']").evaluateAll((inputs) =>
      inputs.map((input) => (input as HTMLInputElement).value),
    );
    expect(new Set(ids).size).toBe(ids.length);

    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.getByRole("heading", { name: `${count + 2} neue Zahlungen gespeichert` })).toBeVisible();
    await expect(savedRows(page)).toHaveCount(count + 2);
  });

  test("one value fills a range; values beyond Beschreibung are left out; editing pastes as usual", async ({ page }) => {
    await openNewCase(page);
    await clip(page, "Porto");
    await cell(page, "Beschreibung", 1).focus();
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press("ControlOrMeta+v");
    for (const row of [1, 2, 3]) {
      await expect(cell(page, "Beschreibung", row)).toHaveValue("Porto");
    }
    await expect(cell(page, "Beschreibung", 4)).toHaveValue("");

    await clip(page, "Miete\tx\ty");
    await cell(page, "Beschreibung", 4).focus();
    await page.keyboard.press("ControlOrMeta+v");
    await expect(cell(page, "Beschreibung", 4)).toHaveValue("Miete");
    await expect(status(page)).toHaveText("1 Zelle eingefügt, 2 Werte ohne Platz in der Tabelle weggelassen");

    await clip(page, "\tund Strom");
    await cell(page, "Beschreibung", 4).focus();
    await page.keyboard.press("F2");
    await page.keyboard.press("ControlOrMeta+v");
    await expect(cell(page, "Beschreibung", 4)).toHaveValue(/^Miete.*und Strom$/);
    await expect(cell(page, "Beschreibung", 5)).toHaveValue("");
  });

  test("cancelled rows are passed over", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar");
    await page.getByRole("checkbox", { name: "Stornieren, Zeile 1" }).check();
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.locator("tr.row-cancelled")).toHaveCount(1);

    await clip(page, "01.05.2026\n02.05.2026");
    await page.locator("#row-1 td").nth(1).focus();
    await page.keyboard.press("ControlOrMeta+v");
    await expect(page.locator("#row-1 td").nth(1)).toContainText("15.03.2026");
    await expect(cell(page, "Zahlungsdatum", 2)).toHaveValue("01.05.2026");
    await expect(cell(page, "Zahlungsdatum", 3)).toHaveValue("02.05.2026");
  });
});

test.describe("rows and undo", () => {
  const rows = (page: Page) => page.locator("table.entry-table tbody tr");
  const status = (page: Page) => page.locator("#sheet-status");
  const toolbar = (page: Page) => page.getByRole("toolbar", { name: "Zeilen" });
  const tool = (page: Page, name: string) => toolbar(page).getByRole("button", { name, exact: true });

  /** Types into a cell by keyboard and leaves it with Enter, as a user would. */
  async function type(page: Page, column: string, row: number, text: string) {
    await cell(page, column, row).focus();
    await page.keyboard.type(text);
    await page.keyboard.press("Enter");
  }

  test("the toolbar inserts and removes rows, which keep their numbers and names in order", async ({ page }) => {
    await openNewCase(page);
    await expect(toolbar(page)).toBeVisible();
    await type(page, "Beschreibung", 2, "Zwei");
    await type(page, "Beschreibung", 3, "Drei");
    await cell(page, "Beschreibung", 2).focus();

    await tool(page, "Zeile einfügen").click();
    await expect(rows(page)).toHaveCount(6);
    await expect(cell(page, "Beschreibung", 3)).toBeFocused();
    await expect(cell(page, "Beschreibung", 3)).toHaveValue("");
    await expect(cell(page, "Beschreibung", 4)).toHaveValue("Drei");
    await expect(rows(page).nth(3).locator("th")).toContainText("4");
    await expect(status(page)).toHaveText("Zeile 3 eingefügt");

    // Above the current row with the keyboard.
    await page.keyboard.press("Alt+Shift+Insert");
    await expect(rows(page)).toHaveCount(7);
    await expect(cell(page, "Beschreibung", 3)).toBeFocused();
    await expect(cell(page, "Beschreibung", 5)).toHaveValue("Drei");

    // Removes the new rows of a range.
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press("Alt+Delete");
    await expect(rows(page)).toHaveCount(5);
    await expect(cell(page, "Beschreibung", 2)).toHaveValue("Zwei");
    await expect(cell(page, "Beschreibung", 3)).toHaveValue("Drei");
    await expect(cell(page, "Beschreibung", 3)).toBeFocused();
    await expect(status(page)).toHaveText("2 Zeilen entfernt");

    await tool(page, "Zeile entfernen").click();
    await expect(rows(page)).toHaveCount(4);
    await expect(cell(page, "Beschreibung", 3)).toHaveValue("");
    await expect(tool(page, "Zeile entfernen")).toBeFocused();

    const ids = await page.locator("table.entry-table [id]").evaluateAll((elements) => elements.map((element) => element.id));
    expect(new Set(ids).size).toBe(ids.length);
  });

  test("saved payments stay; they are cancelled instead", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar");
    const count = await rows(page).count();
    await cell(page, "Beschreibung", 1).focus();
    await tool(page, "Zeile entfernen").click();
    await expect(status(page)).toHaveText("Gespeicherte Zahlungen lassen sich nicht entfernen, nur stornieren.");
    await expect(rows(page)).toHaveCount(count);
  });

  test("undo and redo step back and forth through typing, Storno, pasting and clearing", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar");
    await expect(tool(page, "Rückgängig")).toHaveAttribute("aria-disabled", "true");
    await expect(tool(page, "Wiederholen")).toHaveAttribute("aria-disabled", "true");

    await type(page, "Beschreibung", 2, "Miete");
    await page.getByRole("checkbox", { name: "Stornieren, Zeile 1" }).check();
    await expect(tool(page, "Rückgängig")).toHaveAttribute("aria-disabled", "false");
    await expect(tool(page, "Rückgängig")).toHaveAttribute("title", "Rückgängig: Storno angekreuzt (Strg+Z)");

    await page.keyboard.press("Control+z");
    await expect(page.getByRole("checkbox", { name: "Stornieren, Zeile 1" })).not.toBeChecked();
    await page.keyboard.press("Control+z");
    await expect(cell(page, "Beschreibung", 2)).toHaveValue("");
    await expect(cell(page, "Beschreibung", 2)).toBeFocused();
    await expect(status(page)).toHaveText("Rückgängig: Zelle geändert");
    await page.keyboard.press("Control+y");
    await expect(cell(page, "Beschreibung", 2)).toHaveValue("Miete");
    await page.keyboard.press("Control+Shift+z");
    await expect(page.getByRole("checkbox", { name: "Stornieren, Zeile 1" })).toBeChecked();
    await expect(tool(page, "Wiederholen")).toHaveAttribute("aria-disabled", "true");

    // A paste is one step.
    await page.evaluate(() => {
      const field = document.createElement("textarea");
      field.id = "clip";
      field.value = "Strom\nWasser";
      document.body.append(field);
      field.select();
    });
    await page.keyboard.press("Control+c");
    await page.evaluate(() => document.getElementById("clip")?.remove());
    await cell(page, "Beschreibung", 3).focus();
    await page.keyboard.press("Control+v");
    await expect(cell(page, "Beschreibung", 4)).toHaveValue("Wasser");
    await tool(page, "Rückgängig").click();
    await expect(cell(page, "Beschreibung", 3)).toHaveValue("");
    await expect(cell(page, "Beschreibung", 4)).toHaveValue("");
    await expect(tool(page, "Rückgängig")).toBeFocused();
    await tool(page, "Wiederholen").click();
    await expect(cell(page, "Beschreibung", 4)).toHaveValue("Wasser");

    // Delete empties a range, as one step.
    await cell(page, "Beschreibung", 2).focus();
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press("Shift+ArrowDown");
    await page.keyboard.press("Delete");
    for (const row of [2, 3, 4]) {
      await expect(cell(page, "Beschreibung", row)).toHaveValue("");
    }
    await expect(status(page)).toHaveText("3 Zellen geleert");
    await page.keyboard.press("Control+z");
    await expect(cell(page, "Beschreibung", 2)).toHaveValue("Miete");
    await expect(cell(page, "Beschreibung", 4)).toHaveValue("Wasser");

    // A new change after undoing leaves nothing to redo.
    await type(page, "Beleg-Nr.", 5, "RE-1");
    await expect(tool(page, "Wiederholen")).toHaveAttribute("aria-disabled", "true");
  });

  test("Enter in the last row and „Weitere Zeilen“ add rows without reloading", async ({ page }) => {
    await openNewCase(page);
    const count = await rows(page).count();
    await page.evaluate(() => ((window as unknown as { stayed: boolean }).stayed = true));

    await type(page, "Beschreibung", count, "Porto");
    await expect(rows(page)).toHaveCount(count + 1);
    await expect(cell(page, "Beschreibung", count + 1)).toBeFocused();

    await page.getByRole("button", { name: "Weitere Zeilen" }).click();
    await expect(rows(page)).toHaveCount(count + 6);
    await expect(status(page)).toHaveText("5 Zeilen angefügt");
    await tool(page, "Rückgängig").click();
    await expect(rows(page)).toHaveCount(count + 1);
    await tool(page, "Wiederholen").click();
    await expect(rows(page)).toHaveCount(count + 6);
    expect(await page.evaluate(() => (window as unknown as { stayed?: boolean }).stayed)).toBe(true);

    await fillEntry(page, "Ausgabe", "02.01.2026", "5", "Porto", count);
    await fillEntry(page, "Einnahme", "03.01.2026", "10", "Erstattung", count + 4);
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.getByRole("heading", { name: "2 neue Zahlungen gespeichert" })).toBeVisible();
  });

  test("the toolbar is one tab stop with arrow keys between its buttons", async ({ page }) => {
    await openNewCase(page);
    await page.getByRole("region", { name: "Summen" }).getByRole("link", { name: "Berechnung" }).focus();
    await page.keyboard.press("Tab");
    await expect(tool(page, "Zeile einfügen")).toBeFocused();
    await page.keyboard.press("ArrowRight");
    await expect(tool(page, "Zeile entfernen")).toBeFocused();
    await page.keyboard.press("End");
    await expect(tool(page, "Wiederholen")).toBeFocused();
    await page.keyboard.press("Tab");
    await expect(page.locator("summary", { hasText: "Tastatur" })).toBeFocused();
  });
});

test.describe("leaving with unsaved input", () => {
  /** Clicks the Berechnung link and answers the question about leaving, if one comes. */
  async function leave(page: Page, stay: boolean) {
    const asked: string[] = [];
    const answer = (dialog: Dialog) => {
      asked.push(dialog.type());
      void (stay ? dialog.dismiss() : dialog.accept());
    };
    page.on("dialog", answer);
    await page.getByRole("link", { name: "Berechnung" }).first().click();
    await expect.poll(() => asked).toEqual(["beforeunload"]);
    page.off("dialog", answer);
  }

  test("asks first; typing nothing, taking it back or saving doesn't", async ({ page }) => {
    await openNewCase(page);
    const description = cell(page, "Beschreibung", 1);
    await description.focus();
    await page.keyboard.type("Porto");
    await leave(page, true);
    await expect(page).toHaveURL(/\/entries$/);
    await expect(description).toHaveValue("Porto");

    // Deleted again: nothing to lose.
    await description.fill("");
    await page.getByRole("link", { name: "Berechnung" }).first().click();
    await expect(page).toHaveURL(/\/calculation$/);

    await page.goBack();
    await expect(page).toHaveURL(/\/entries$/);
    await fillEntry(page, "Ausgabe", "02.01.2026", "5", "Porto");
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.getByRole("heading", { name: "1 neue Zahlung gespeichert" })).toBeVisible();
  });

  test("a pasted value and a ticked Storno count as unsaved too", async ({ page }) => {
    await openNewCase(page);
    await addEntry(page, "Einnahme", "15.03.2026", "1.000", "Honorar");
    await page.getByRole("checkbox", { name: "Stornieren, Zeile 1" }).check();
    await leave(page, true);
    await page.getByRole("checkbox", { name: "Stornieren, Zeile 1" }).uncheck();

    await page.evaluate(() => {
      const field = document.createElement("textarea");
      field.id = "clip";
      field.value = "Miete";
      document.body.append(field);
      field.select();
    });
    await page.keyboard.press("ControlOrMeta+c");
    await page.evaluate(() => document.getElementById("clip")?.remove());
    await cell(page, "Beschreibung", 2).focus();
    await page.keyboard.press("ControlOrMeta+v");
    await expect(cell(page, "Beschreibung", 2)).toHaveValue("Miete");
    await leave(page, false);
    await expect(page).toHaveURL(/\/calculation$/);
  });

  test("a table sent back with errors holds unsaved input", async ({ page }) => {
    await openNewCase(page);
    await fillEntry(page, "Einnahme", "15.03.2025", "100", "Honorar");
    await page.getByRole("button", { name: "Zahlungen speichern" }).click();
    await expect(page.locator(".error-summary")).toBeFocused();
    await cell(page, "Beschreibung", 2).click();
    await leave(page, true);
    await expect(cell(page, "Beschreibung", 1)).toHaveValue("Honorar");
  });
});

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  test("the cards are a form, not a grid", async ({ page }) => {
    await openNewCase(page);
    await expect(page.locator("table.entry-table")).not.toHaveAttribute("role", "grid");
    await expect(page.locator("summary", { hasText: "Tastatur" })).toBeHidden();
    await expect(page.getByRole("toolbar", { name: "Zeilen" })).toBeHidden();
    await expect(page.locator("table.entry-table tbody [tabindex]:not(.date-button)")).toHaveCount(0);
    await cell(page, "Beschreibung", 1).focus();
    await page.keyboard.press("ArrowDown");
    await expect(cell(page, "Beschreibung", 1)).toBeFocused();
  });

  test("a wrong value shows its message below the field once it is left", async ({ page }) => {
    await openNewCase(page);
    await cell(page, "Zahlungsdatum", 1).fill("31.4.");
    await cell(page, "Betrag in Euro", 1).focus();
    await expect(page.locator("#date-1-error")).toBeVisible();
    await expect(page.locator("#date-1-error")).toHaveText("Diesen Tag gibt es im Kalender nicht. Zahlungsdatum prüfen.");
  });

  for (const scheme of ["light", "dark"] as const) {
    test(`form, list and entry page reflow without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await openNewCase(page);
      const width = () => page.evaluate(() => document.documentElement.scrollWidth);

      await fillEntry(page, "Ausgabe", "01.02.2026", "1.234.567,89", "Eine recht lange Beschreibung einer Zahlung");
      await page.getByRole("button", { name: "Zahlungen speichern" }).click();
      await expect(savedRows(page)).toHaveCount(1);
      expect(await width()).toBeLessThanOrEqual(320);

      // The longest description, with a reference too long for any line,
      // wraps inside the table instead of widening it.
      const reference = "SVWZ+" + "RE2026014KUNDENNUMMER4711".repeat(4);
      const longest = (reference + " " + "Leistungszeitraum Januar bis März ".repeat(10)).slice(0, 300).trim();
      await fillEntry(page, "Einnahme", "02.02.2026", "1,00", longest, 2);
      await page.getByRole("button", { name: "Zahlungen speichern" }).click();
      await expect(savedRows(page)).toHaveCount(2);
      expect(await width()).toBeLessThanOrEqual(320);
      const long = page.locator(`input[value="${longest}"]`);
      expect((await long.boundingBox())!.width).toBeLessThanOrEqual(320);

      // Measure only once the next page has loaded with its styles.
      await historyLink(page, "Eine recht lange Beschreibung einer Zahlung").click();
      await page.waitForURL(/\/entries\/[0-9a-f-]+$/);
      expect(await width()).toBeLessThanOrEqual(320);
      await page.getByRole("link", { name: "Korrigieren" }).click();
      await page.waitForURL(/\/correct$/);
      expect(await width()).toBeLessThanOrEqual(320);
    });
  }
});
