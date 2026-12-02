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

/** Runs axe with the WCAG 2.2 A and AA rules and expects no violations. */
export async function expectNoAxeViolations(page: Page) {
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  expect(results.violations).toEqual([]);
}
