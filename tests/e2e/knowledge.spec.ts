// „Steuerwissen“: the help articles, served by the instance itself.

import type { Page } from "@playwright/test";
import { expect, expectNoAxeViolations, test } from "./fixtures";

const TITLE = "Gewinn in der Einnahmenüberschussrechnung";

/** A link of the main navigation. */
const nav = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Hauptnavigation" }).getByRole("link", { name, exact: true });

/** Creates a case for 2026 and opens it. */
async function newCase(page: Page) {
  const label = `Wissen ${Date.now()}-${Math.floor(Math.random() * 1e6)}`;
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
  await page.getByRole("button", { name: "Steuerfall anlegen" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
}

test("the navigation leads to the index and on to an article", async ({ page }) => {
  await page.goto("/");
  await nav(page, "Steuerwissen").click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Steuerwissen");
  await expect(nav(page, "Steuerwissen")).toHaveAttribute("aria-current", "page");
  await page.getByRole("link", { name: TITLE }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(TITLE);
  await expect(page.getByText("Noch nicht fachlich geprüft")).toBeVisible();
  await expect(page.getByRole("region", { name: "Beispiel" })).toContainText("24.000,00 €");
  await page.getByRole("link", { name: "Zurück zu Steuerwissen" }).click();
  await expect(page).toHaveURL(/\/knowledge$/);
});

test("a question's help opens its section and leads back to the question", async ({ page }) => {
  await newCase(page);
  await page.getByRole("link", { name: "Steuerinterview beginnen" }).click();
  const question = page.url().replace(/\/[^/]+$/, "/mixed-use");
  await page.goto(question);
  await page.getByRole("link", { name: `Mehr dazu im Steuerwissen: ${TITLE}` }).click();
  await expect(page).toHaveURL(/\/knowledge\/eur-gewinn\?back=.*#wann-nicht$/);
  await expect(page.getByRole("heading", { name: "Wann nicht", level: 2 })).toBeInViewport();
  await page.getByRole("link", { name: "Zurück zur Frage" }).click();
  await expect(page).toHaveURL(question);
});

for (const scheme of ["light", "dark"] as const) {
  test.describe(`${scheme} theme`, () => {
    test.use({ colorScheme: scheme });

    test("index and article pass axe", async ({ page }) => {
      await page.goto("/knowledge");
      await expectNoAxeViolations(page);
      await page.goto("/knowledge/eur-gewinn");
      await expectNoAxeViolations(page);
    });
  });
}

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  for (const scheme of ["light", "dark"] as const) {
    test(`the article reflows without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      for (const path of ["/knowledge", "/knowledge/eur-gewinn"]) {
        await page.goto(path);
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
      }
    });
  }
});
