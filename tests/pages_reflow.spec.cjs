// The visitor docs must remain readable at 320 CSS pixels and 200% text size.
// Serve the generated files in memory so root-relative URLs and CSP stay intact.
const { test, expect } = require("@playwright/test");
const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "../docs/pages");
const origin = "https://visitor.invalid";
const files = new Map();
for (const name of fs.readdirSync(root, { recursive: true, withFileTypes: true })) {
  if (!name.isFile()) continue;
  const file = path.join(name.parentPath, name.name);
  const url = "/" + path.relative(root, file).split(path.sep).join("/");
  files.set(url.replace(/\/index\.html$/, "/"), file);
}

async function serve(page, errors) {
  await page.route("**/*", route => {
    const url = new URL(route.request().url());
    const file = url.origin === origin && files.get(url.pathname);
    if (file) return route.fulfill({ path: file });
    errors.push("Unexpected request " + url.pathname);
    return route.abort();
  });
}

async function checkText(page) {
  return page.evaluate(async () => {
    await document.fonts.ready;
    const problems = [];
    if (getComputedStyle(document.documentElement).fontSize !== "32px") problems.push("text scale");
    if (document.documentElement.scrollWidth > innerWidth) problems.push("page width");
    for (const element of document.querySelectorAll("h1,h2,h3,p,a,button,summary,li,dt,dd,figcaption")) {
      const rect = element.getBoundingClientRect();
      if (rect.width <= 2 || element.closest(".sr")) continue;
      if (rect.left < -1 || rect.right > innerWidth + 1 ||
          (element.clientWidth && element.scrollWidth > element.clientWidth + 2)) {
        problems.push(element.tagName + " " + element.textContent.trim().slice(0, 50));
      }
    }
    return problems;
  });
}

test.use({ offline: true, serviceWorkers: "block" });
for (const width of [320, 390, 820, 1440]) {
  test("visitor pages at double text size, width " + width, async ({ page }) => {
    test.setTimeout(180000);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await serve(page, errors);
    await page.setViewportSize({ width, height: 840 });
    // Full-page magnification also scales the fixed-size header controls.
    if (width === 320) {
      for (const prefix of ["", "/nl", "/de", "/fr", "/es"]) {
        await page.goto(origin + prefix + "/docs/future/");
        await page.evaluate(() => { document.body.style.zoom = "200%"; });
        await page.evaluate(() => document.fonts.ready);
        const home = page.locator(".top .brand");
        await expect(home).toHaveAccessibleName("Baryon OS");
        let right = 0;
        for (const control of [home, page.locator('.top [popovertarget="pages"]'),
                               page.locator('.top [popovertarget="langs"]')]) {
          const box = await control.boundingBox();
          expect(box.x).toBeGreaterThanOrEqual(right);
          right = box.x + box.width;
          expect(right).toBeLessThanOrEqual(width);
        }
      }
    }
    const cdp = await page.context().newCDPSession(page);
    await cdp.send("Page.setFontSizes", { fontSizes: { standard: 32, fixed: 26 } });
    const languages = new Set();
    for (const [url, file] of files) {
      if (!file.endsWith(".html")) continue;
      await page.goto(origin + url);
      expect(await checkText(page), url).toEqual([]);
      const language = await page.locator("html").getAttribute("lang");
      if (languages.has(language) || url.endsWith(".html")) continue;
      languages.add(language);
      await expect(page.locator("h1")).toBeVisible();
      expect(await page.evaluate(() => [...document.fonts].some(
        face => face.family === "Inter" && face.status === "loaded"))).toBe(true);
      for (const menu of ["pages", "langs"]) {
        const opener = page.locator('button[popovertarget="' + menu + '"]:visible').first();
        await opener.focus();
        await page.keyboard.press("Enter");
        await expect(page.locator("#" + menu)).toBeVisible();
        expect(await checkText(page), url + menu).toEqual([]);
        await page.keyboard.press("Escape");
        await expect(opener).toBeFocused();
      }
    }
    expect([...languages].sort()).toEqual(["de", "en", "es", "fr", "nl"]);
    expect(errors).toEqual([]);
  });
}

for (const locale of ["en", "nl", "de", "fr", "es"]) {
  test.describe("Language suggestion in " + locale, () => {
    test.use({ locale });
    test("dismissal stays readable at double text size", async ({ page }) => {
      const errors = [];
      await serve(page, errors);
      const cdp = await page.context().newCDPSession(page);
      await cdp.send("Page.setFontSizes", { fontSizes: { standard: 32, fixed: 26 } });
      await page.goto(origin + (locale === "en" ? "/nl/" : "/"));
      const button = page.locator(".language-offer button");
      await expect(button).toBeVisible();
      for (const width of [320, 390]) {
        await page.setViewportSize({ width, height: 840 });
        expect(await checkText(page)).toEqual([]);
        expect(await button.evaluate(element => {
          const label = document.createRange();
          label.selectNodeContents(element);
          return label.getClientRects().length;
        })).toBe(1);
      }
      await button.focus();
      await page.keyboard.press("Enter");
      await expect(button).toHaveCount(0);
      await expect(page.locator('.top [popovertarget="langs"]')).toBeFocused();
      expect(errors).toEqual([]);
    });
  });
}
