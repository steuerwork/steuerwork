// The component guide: every component at once, so one accessibility
// check covers all of them in both themes and at the smallest width.

import type { Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

const GUIDE = "/dev/components";

/** Opens everything that is folded away, so axe checks it too. */
async function openAll(page: Page) {
  for (const summary of await page.locator("main details > summary").all()) {
    await summary.click();
  }
  await expect(page.locator("main details:not([open])")).toHaveCount(0);
}

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("every component passes axe", async ({ page }) => {
      await page.goto(GUIDE);
      await expect(page.getByRole("heading", { level: 1, name: "Komponenten" })).toBeVisible();
      await openAll(page);
      await expectNoAxeViolations(page);
    });

    test("a wrong cell's message passes axe while it shows", async ({ page }) => {
      await page.goto(GUIDE);
      await page.getByRole("textbox", { name: "Betrag in Euro, Zeile 2" }).focus();
      await expect(page.locator(".cell-invalid .cell-error")).toBeVisible();
      await expectNoAxeViolations(page);
    });
  });
}

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  for (const scheme of ["light", "dark"] as const) {
    test(`every component reflows without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await page.goto(GUIDE);
      await openAll(page);
      const width = await page.evaluate(() => document.documentElement.scrollWidth);
      expect(width).toBeLessThanOrEqual(320);
    });
  }

  // Stacked, each value has its label above it in the same cell. A line
  // through the cell would run through the label as well.
  test("a cancelled row strikes through its values, not their labels", async ({ page }) => {
    await page.goto(GUIDE);
    const cell = page.locator("#editable-table .row-cancelled .cell-text").first();
    await expect(cell.locator(".cell-label")).toBeVisible();
    const line = (element: Element) => getComputedStyle(element).textDecorationLine;
    expect(await cell.evaluate(line)).toBe("none");
    expect(await cell.locator(".cell-value").evaluate(line)).toBe("line-through");
  });
});
