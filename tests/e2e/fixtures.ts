// Shared by all browser tests.

import AxeBuilder from "@axe-core/playwright";
import { test as base, expect, type Page } from "@playwright/test";

export { expect };

// Every test fails if the page tries to reach anything but the server.
export const test = base.extend<{ foreignRequests: string[] }>({
  foreignRequests: [
    async ({ context, baseURL }, use) => {
      const origin = new URL(baseURL!).origin;
      const foreign: string[] = [];
      await context.route("**/*", (route) => {
        const url = route.request().url();
        if (url.startsWith("data:") || new URL(url).origin === origin) {
          return route.continue();
        }
        foreign.push(url);
        return route.abort("blockedbyclient");
      });
      await use(foreign);
      expect(foreign, "requests that left the origin").toEqual([]);
    },
    { auto: true },
  ],
});

/**
 * Runs axe with the WCAG 2.2 A and AA rules and expects no violations.
 *
 * axe measures colours as they are at that instant. After a click the
 * pointer still rests on the clicked control, so a hover transition may be
 * half-way; WebKit once reported a submit button in such an in-between
 * colour. With reduced motion the tokens make transitions instant, so
 * moving the pointer away settles every colour at once. A transition that
 * started before, such as a hover on a page that loaded under the resting
 * pointer, keeps its duration, so the check also waits for those to end.
 */
export async function expectNoAxeViolations(page: Page) {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.mouse.move(0, 0);
  await page.evaluate(() => Promise.allSettled(document.getAnimations().map((animation) => animation.finished)));
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  expect(results.violations).toEqual([]);
}
