// Signs in once for all browser tests and keeps the session in a file.
//
// The test database outlives a run: on a fresh one this sets up the first
// account with the server's fixed setup code, afterwards it signs in.

import { expect, test } from "@playwright/test";
import { PASSWORD, USERNAME } from "./account";
import { expectNoAxeViolations } from "./fixtures";
import { SESSION_FILE, SETUP_CODE } from "./playwright.config";


test("sign in", async ({ page }) => {
  await page.goto("/");
  if (new URL(page.url()).pathname === "/setup") {
    // Only a fresh database shows the setup, as CI always has.
    await expectNoAxeViolations(page);
    await page.getByRole("textbox", { name: "Einrichtungscode" }).fill(SETUP_CODE);
    await page.getByRole("textbox", { name: "Name (Pflichtangabe)", exact: true }).fill("Test");
    await page.getByRole("textbox", { name: "Benutzername" }).fill(USERNAME);
    await page.locator("#password").fill(PASSWORD);
    await page.getByRole("button", { name: "Einrichten und anmelden" }).click();
  } else {
    await page.getByRole("textbox", { name: "Benutzername" }).fill(USERNAME);
    await page.locator("#password").fill(PASSWORD);
    await page.getByRole("button", { name: "Anmelden" }).click();
  }
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Übersicht");
  await page.context().storageState({ path: SESSION_FILE });
});
