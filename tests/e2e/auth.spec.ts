// Signing in and out. Each test starts without a session of its own, so
// logging out doesn't end the session the other tests share.

import type { Page } from "@playwright/test";
import { PASSWORD, USERNAME } from "./account";
import { expect, expectNoAxeViolations, test } from "./fixtures";

test.use({ storageState: { cookies: [], origins: [] } });

async function signIn(page: Page, password = PASSWORD) {
  await page.getByRole("textbox", { name: "Benutzername" }).fill(USERNAME);
  await page.locator("#password").fill(password);
  await page.getByRole("button", { name: "Anmelden" }).click();
}

test("a page asked for opens after signing in, and logging out ends it", async ({ page }) => {
  await page.goto("/knowledge");
  await expect(page).toHaveURL(/\/login\?next=\/knowledge$/);
  await expect(page.getByRole("navigation", { name: "Hauptnavigation" })).toHaveCount(0);

  await signIn(page);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Steuerwissen");

  // The account menu names the person and the Bereich.
  const menu = page.locator("details.account-menu");
  await menu.getByText("Test").click();
  await expect(menu).toContainText("Bereich");
  await menu.getByRole("button", { name: "Abmelden" }).click();
  await expect(page.getByRole("status")).toContainText("Abgemeldet");

  await page.goto("/");
  await expect(page).toHaveURL(/\/login/);
});

test("a wrong password is refused without saying which part was wrong", async ({ page }) => {
  await page.goto("/login");
  await signIn(page, "falsch falsch falsch");
  const summary = page.locator(".error-summary");
  await expect(summary).toBeFocused();
  await expect(summary).toContainText("Benutzername oder Passwort stimmt nicht.");
  await expect(page.getByRole("textbox", { name: "Benutzername" })).toHaveValue(USERNAME);
  await expect(page.locator("#password")).toHaveValue("");
});

test("the password can be shown before signing in", async ({ page }) => {
  await page.goto("/login");
  const field = page.locator("#password");
  await field.fill("geheim");
  await page.getByRole("button", { name: "Anzeigen" }).click();
  await expect(field).toHaveAttribute("type", "text");
  await expect(page.getByRole("button", { name: "Verbergen" })).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "Verbergen" }).click();
  await expect(field).toHaveAttribute("type", "password");
});

for (const scheme of ["light", "dark"] as const) {
  test(`the login page passes axe (${scheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto("/login");
    await expectNoAxeViolations(page);
    await signIn(page, "falsch falsch falsch");
    await expectNoAxeViolations(page);
  });
}

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  test("the login page reflows without horizontal scrolling", async ({ page }) => {
    await page.goto("/login");
    const width = await page.evaluate(() => document.documentElement.scrollWidth);
    expect(width).toBeLessThanOrEqual(320);
  });
});
