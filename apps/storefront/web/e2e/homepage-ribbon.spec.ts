import { resolve } from "node:path";
import { expect, test, type Page } from "@playwright/test";

const film = (page: Page) => page.getByRole("region", { name: "Featured furniture film", exact: true });
const gallery = (page: Page) => page.getByRole("region", { name: "Featured furniture", exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const movie = /\/films\/afterlight(?:-mobile)?\.mp4$/;
const chapters = [
  ["Hamilton Dining Table", 0],
  ["Zoe Dining Chair", 6],
  ["Davis Coffee Table Set", 10],
  ["Maya Dining Chair", 14],
  ["Parks Console Table", 20],
  ["Simone King Bed – Antique Gold", 26],
] as const;

test.skip(process.env.STOREFRONT_TEST_HOMEPAGE_HERO !== "true", "Seed the Medusa homepage fixture");

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("storefront-analytics-consent-v1", "rejected"));
  await page.route((url) => decodeURIComponent(url.href).includes("/static/homepage-rooms-"),
    (route) => route.fulfill({ path: resolve(__dirname, "../public/demo/arc-angle.jpg"), contentType: "image/jpeg" }));
});

for (const width of [390, 1440]) {
  test(`one muted film follows all six featured products, then loops at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const sources = new Set<string>();
    page.on("request", (request) => {
      if (movie.test(request.url())) sources.add(new URL(request.url()).pathname);
    });
    await page.goto("/");
    const video = film(page).locator("video");
    await expect(video).toHaveCount(1);
    await expect(video).toHaveJSProperty("muted", true);
    await expect(video).toHaveJSProperty("playsInline", true);
    await expect(video).toHaveJSProperty("controls", false);
    await expect(video).toHaveJSProperty("loop", true);
    await expect(video).toHaveJSProperty("duration", 30);
    await expect(video).toHaveJSProperty("videoWidth", width === 390 ? 1280 : 2560);
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.currentTime)).toBeGreaterThan(0);
    await video.evaluate((v: HTMLVideoElement) => { v.playbackRate = 3; });
    for (const [name, start] of [...chapters, chapters[0]]) {
      const current = film(page).getByRole("link", { name, exact: true });
      await expect(current).toBeVisible();
      const time = await video.evaluate((v: HTMLVideoElement) => v.currentTime);
      expect(time).toBeGreaterThanOrEqual(start - 0.2);
      expect(time).toBeLessThan(start + 4);
      const href = await gallery(page).getByRole("link", { name, exact: true }).getAttribute("href");
      await expect(current).toHaveAttribute("href", href!);
    }
    await expect(film(page)).toHaveAttribute("data-slide", "false");
    expect([...sources]).toEqual([width === 390 ? "/films/afterlight-mobile.mp4" : "/films/afterlight.mp4"]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });
}

test("desktop keyboard skips the covered chapter and keeps focus visible after a jump", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await button(page, "Pause film").click();
  await film(page).getByRole("link", { name: "Hamilton Dining Table" }).focus();
  await page.keyboard.press("Tab");
  await expect(button(page, "Show Zoe Dining Chair, 02")).toBeFocused();
  await button(page, "Show Parks Console Table, 05").press("Enter");
  await expect(film(page).getByRole("link", { name: "Parks Console Table" })).toBeFocused();
  await expect(film(page)).toHaveAttribute("data-slide", "false");
});

test("phone keeps chapter numbers selectable if room photos fail", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.route(url => decodeURIComponent(url.href).includes("/static/homepage-rooms-"),
    route => route.fulfill({ status: 404 }));
  await page.goto("/");
  const chapter = button(page, "Show Parks Console Table, 05");
  await expect(chapter.getByText("05")).toBeVisible();
  await chapter.click();
  await expect(chapter).toHaveAttribute("aria-pressed", "true");
  await expect(chapter).toHaveJSProperty("tabIndex", 0);
});

test("phone chapter selection opens the exact finish and full view preserves time, sound and focus", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 690 });
  await page.goto("/");
  const video = film(page).locator("video");
  await expect(video).toHaveJSProperty("paused", false);
  await button(page, "Unmute film").click();
  await button(page, "Pause film").click();
  await expect(video).toHaveJSProperty("paused", true);
  await button(page, "Show Simone King Bed – Antique Gold, 06").click();
  await expect(film(page).getByRole("link", { name: "Simone King Bed – Antique Gold" })).toBeVisible();
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.currentTime)).toBeGreaterThanOrEqual(26);
  const time = await video.evaluate((v: HTMLVideoElement) => v.currentTime);
  const inline = await video.elementHandle();
  const expand = button(page, "Open full view");
  await expand.press("Enter");
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeVisible();
  expect(await dialog.locator("video").evaluate((v, node) => v === node, inline)).toBe(true);
  await expect(video).toHaveJSProperty("muted", false);
  await expect(video).toHaveJSProperty("currentTime", time);
  await page.keyboard.press("Escape");
  await expect(expand).toBeFocused();
  await expect(video).toHaveJSProperty("paused", true);
  await film(page).getByRole("link", { name: "Simone King Bed – Antique Gold" }).click();
  await expect(page).toHaveURL(/\/product\/firstout-group-51632a5c-8dfc-55d5-9d12-b1e05f4ac5ee\?variant=variant_01M81S4Q7WQVN0Y4AGDAV361BW$/);
});

test("reduced motion waits for a request and keyboard selection respects pause", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  const requests: string[] = [];
  page.on("request", (request) => { if (movie.test(request.url())) requests.push(request.url()); });
  await page.goto("/");
  const video = film(page).locator("video");
  await expect(button(page, "Play film")).toBeVisible();
  await expect(video).toHaveJSProperty("paused", true);
  expect(requests).toEqual([]);
  await button(page, "Show Parks Console Table, 05").press("Enter");
  await expect(film(page).getByRole("link", { name: "Parks Console Table" })).toBeVisible();
  await expect(video).toHaveJSProperty("paused", true);
  await button(page, "Play film").press("Enter");
  await expect(video).toHaveJSProperty("paused", false);
  await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.currentTime)).toBeGreaterThan(20);
});

test("data saver defers media and an explicit play loads the lighter film", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(navigator, "connection", { value: { saveData: true } }));
  await page.goto("/");
  const video = film(page).locator("video");
  await expect(button(page, "Play film")).toBeVisible();
  await expect(video).not.toHaveAttribute("src");
  await button(page, "Play film").click();
  await expect(video).toHaveAttribute("src", "/films/afterlight-mobile.mp4");
  await expect(video).toHaveJSProperty("paused", false);
  await button(page, "Unmute film").click();
  await expect(video).toHaveJSProperty("muted", false);
  await page.evaluate(() => window.scrollTo({ top: document.body.scrollHeight, behavior: "instant" }));
  await expect(video).toHaveJSProperty("paused", true);
  await expect(video).toHaveJSProperty("muted", true);
});

test("unavailable media leaves the original shopping links and gallery usable", async ({ page }) => {
  await page.route(movie, (route) => route.fulfill({ status: 404 }));
  const failed = page.waitForResponse(movie);
  await page.goto("/");
  expect((await failed).status()).toBe(404);
  await expect(film(page)).toBeHidden();
  await expect(gallery(page).getByRole("link")).toHaveCount(6);
  await button(page, "Studio").click();
  await expect(button(page, "Studio")).toHaveAttribute("aria-pressed", "true");
  await expect(gallery(page).getByRole("link", { name: "Davis Coffee Table Set" })).toHaveAttribute("href", /\/product\//);
});
