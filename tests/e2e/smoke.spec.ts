// Smoke test of the page shell: themes, keyboard, accessibility checks,
// small screens and the guarantee that nothing loads from another origin.

import AxeBuilder from "@axe-core/playwright";
import { test as base, expect, type Page } from "@playwright/test";

// Every test fails if the page tries to reach anything but the server.
const test = base.extend<{ foreignRequests: string[] }>({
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

const CANVAS = { light: "rgb(245, 247, 255)", dark: "rgb(17, 24, 39)" };

async function canvas(page: Page): Promise<string> {
  return page.locator("body").evaluate((body) => getComputedStyle(body).backgroundColor);
}

async function chooseTheme(page: Page, label: "System" | "Hell" | "Dunkel") {
  await page.locator(".theme-switch summary").click();
  await page.getByRole("radio", { name: label }).check();
  await page.getByRole("button", { name: "Übernehmen" }).click();
}

for (const scheme of ["light", "dark"] as const) {
  test.describe(`system theme ${scheme}`, () => {
    test.use({ colorScheme: scheme });

    test("follows the operating system and passes axe", async ({ page }) => {
      await page.goto("/");
      await expect(page.locator("html")).not.toHaveAttribute("data-theme");
      expect(await canvas(page)).toBe(CANVAS[scheme]);

      const results = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
        .analyze();
      expect(results.violations).toEqual([]);
    });

    test("passes axe with the theme menu open", async ({ page }) => {
      await page.goto("/");
      await page.locator(".theme-switch summary").click();
      const results = await new AxeBuilder({ page })
        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
        .analyze();
      expect(results.violations).toEqual([]);
    });
  });
}

test.describe("without JavaScript", () => {
  test.use({ javaScriptEnabled: false, colorScheme: "light" });

  test("the switcher stores the theme across reloads", async ({ page }) => {
    await page.goto("/");
    await chooseTheme(page, "Dunkel");
    await expect(page).toHaveURL("/");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
    await expect(page.locator(".theme-switch summary")).toContainText("Dunkel");

    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");

    await chooseTheme(page, "Hell");
    await expect(page.locator("html")).toHaveAttribute("data-theme", "light");

    await chooseTheme(page, "System");
    await expect(page.locator("html")).not.toHaveAttribute("data-theme");
  });
});

test("an explicit choice wins over the operating system", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto("/");
  await chooseTheme(page, "Dunkel");
  expect(await canvas(page)).toBe(CANVAS.dark);

  await chooseTheme(page, "System");
  expect(await canvas(page)).toBe(CANVAS.light);
  // System mode follows a change of the OS setting without reloading.
  await page.emulateMedia({ colorScheme: "dark" });
  expect(await canvas(page)).toBe(CANVAS.dark);
});

test("print is always light", async ({ page }) => {
  await page.goto("/");
  await chooseTheme(page, "Dunkel");
  await page.emulateMedia({ media: "print" });
  expect(await canvas(page)).toBe(CANVAS.light);
});

test("keyboard reaches content and the theme switcher", async ({ page }) => {
  await page.goto("/");

  await page.keyboard.press("Tab");
  const skip = page.getByRole("link", { name: "Zum Inhalt springen" });
  await expect(skip).toBeFocused();
  await expect(skip).toBeInViewport();
  const outline = await skip.evaluate((el) => getComputedStyle(el).outlineStyle);
  expect(outline).not.toBe("none");

  await page.keyboard.press("Enter");
  await expect(page.locator("main")).toBeFocused();

  // Open the switcher, pick a mode with the arrow keys and submit.
  const summary = page.locator(".theme-switch summary");
  await summary.focus();
  await page.keyboard.press("Enter");
  await expect(page.locator(".theme-switch")).toHaveAttribute("open", "");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("radio", { name: "System" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("radio", { name: "Hell" })).toBeChecked();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Übernehmen" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
});

test.describe("on a 320 px wide screen", () => {
  test.use({ viewport: { width: 320, height: 640 } });

  for (const scheme of ["light", "dark"] as const) {
    test(`content reflows without horizontal scrolling (${scheme})`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await page.goto("/");
      await page.locator(".theme-switch summary").click();
      const width = await page.evaluate(() => document.documentElement.scrollWidth);
      expect(width).toBeLessThanOrEqual(320);
    });
  }
});

test("Cabin loads from the server", async ({ page }) => {
  const fontResponse = page.waitForResponse((r) => r.url().endsWith("/Cabin-Variable.woff2"));
  await page.goto("/");
  expect((await fontResponse).status()).toBe(200);
  const loaded = await page.evaluate(async () => {
    await document.fonts.ready;
    return [...document.fonts].some((face) => face.family.replace(/"/g, "") === "Cabin" && face.status === "loaded");
  });
  expect(loaded).toBe(true);
});

test("no text is transformed to capitals", async ({ page }) => {
  await page.goto("/");
  await page.locator(".theme-switch summary").click();
  const uppercased = await page.evaluate(() =>
    [...document.querySelectorAll("body *")]
      .filter((el) => getComputedStyle(el).textTransform !== "none")
      .map((el) => el.tagName),
  );
  expect(uppercased).toEqual([]);
});
