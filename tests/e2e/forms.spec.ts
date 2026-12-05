// Forms are sent once: while a submission is on its way, another one of
// the same form is ignored and its button is marked as busy.

import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

async function fillNewCase(page: Page, label: string) {
  await page.goto("/");
  await page.getByRole("textbox", { name: "Bezeichnung" }).fill(label);
  await page.getByRole("textbox", { name: "Steuerjahr" }).fill("2026");
}

/**
 * Answers every POST to /cases with "204 No Content", so the browser stays
 * on the page as if the answer were still on its way, and counts them.
 */
async function answerWithoutNavigating(page: Page) {
  const sent = { posts: 0 };
  await page.route("**/cases", (route) => {
    if (route.request().method() !== "POST") {
      return route.continue();
    }
    sent.posts += 1;
    return route.fulfill({ status: 204 });
  });
  return sent;
}

test("while a form is on its way, it is not sent again", async ({ page }) => {
  await fillNewCase(page, `Unterwegs ${Date.now()}`);
  const sent = await answerWithoutNavigating(page);
  const button = page.getByRole("button", { name: "Steuerfall anlegen" });

  await button.click();
  await expect(button).toHaveAttribute("aria-disabled", "true");
  await expect.poll(() => sent.posts).toBe(1);
  // Enter in a field sends the form again, as a second click would.
  await page.getByRole("textbox", { name: "Steuerjahr" }).press("Enter");
  // Give a second request time to arrive, if one were sent.
  await page.waitForTimeout(500);
  expect(sent.posts).toBe(1);
});

test("a form can be sent again when its answer doesn't come", async ({ page }) => {
  await page.clock.install();
  await fillNewCase(page, `Wartet ${Date.now()}`);
  const sent = await answerWithoutNavigating(page);
  const button = page.getByRole("button", { name: "Steuerfall anlegen" });

  await button.click();
  await expect(button).toHaveAttribute("aria-disabled", "true");
  await page.clock.runFor(5000);
  await expect(button).not.toHaveAttribute("aria-disabled");
  await page.getByRole("textbox", { name: "Steuerjahr" }).press("Enter");
  await expect.poll(() => sent.posts).toBe(2);
});
