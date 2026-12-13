import { expect, test, type Page } from "@playwright/test";

const hamilton = "/product/455a6170-43a3-4808-b3d2-1681d70a3782";
const maya = "/product/e0b625e6-494b-4b0c-96e8-04524f742258";
const parks = "/product/853f5295-1d16-4e50-b9af-96116c9e89dd";
const delphine = "/product/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const simone = "/product/firstout-group-51632a5c-8dfc-55d5-9d12-b1e05f4ac5ee";
const products = [
  ["Hamilton", "hamilton", hamilton],
  ["Maya", "maya", maya],
  ["Parks", "parks", parks],
  ["Delphine", "delphine", delphine],
  ["Simone", "simone-graphite", simone],
  ["Simone", "simone-antique", simone + "?variant=variant_P62686PC4"],
  ["Eva", "eva", "/product/bca90658-de12-4937-9f14-16a53588174a"],
  ["Hayden", "hayden", "/product/c02d0c9c-cfc0-44d1-884c-de20cfc781c6"],
  ["Chela", "chela-round", "/product/3ae5238e-4882-4ca2-8817-fcfc6fe18afc"],
  ["Chela", "chela-rect", "/product/a32f7a15-f21b-492c-bfd7-405d9e3eec1e"],
  ["Glass-Top", "glass-top", "/product/f2862f06-6712-4f6a-8098-9baec5e4361b"],
  ["Saturn", "saturn", "/product/b1ed80f4-2351-40f6-afdc-df30e3f6ce7a"],
  ["Cassia", "cassia", "/product/00f93cc1-a900-4275-82b1-5797b4c2b470"],
  ["Chrome", "chrome", "/product/f762a48b-7115-4c93-a541-f68c411b214c"],
];

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const film = (page: Page) => page.locator("[data-main-image] video");

test.skip(process.env.STOREFRONT_TEST_PRODUCT_FILMS !== "true", "Seed the Medusa fixture with STOREFRONT_TEST_PRODUCT_FILMS=true");

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("storefront-analytics-consent-v1", "rejected"));
});

for (const [name, key, path] of products) {
  test(`${key} shows the first photo before loading its own muted film and keeps all six photos`, async ({ page }) => {
    await page.goto(path);
    const video = film(page);
    const thumbnails = page.getByRole("group", { name: "Product images" });
    const clip = button(page, `Show the ${name} film`);
    await expect(thumbnails.getByRole("button")).toHaveCount(7);
    await expect(thumbnails.getByRole("button").first()).toHaveAttribute("aria-label", "Show image 1 of 6");
    await expect(thumbnails.getByRole("button").nth(1)).toHaveAttribute("aria-label", `Show the ${name} film`);
    await expect(button(page, "Show image 1 of 6")).toHaveAttribute("aria-pressed", "true");
    await expect(clip).toHaveAttribute("aria-pressed", "false");
    await expect(video).not.toHaveAttribute("src", /.+/);
    await clip.click();
    await expect(video).toHaveCount(1);
    await expect(video).toHaveAttribute("src", "/films/" + key + ".mp4");
    await expect(video).toHaveJSProperty("muted", true);
    await expect(video).toHaveJSProperty("playsInline", true);
    await expect(video).toHaveJSProperty("loop", true);
    await expect(video).toHaveJSProperty("controls", false);
    const original = name === "Parks" || name === "Maya";
    await expect(video).toHaveJSProperty("videoWidth", original ? 2560 : 3840, { timeout: 15000 });
    await expect(video).toHaveJSProperty("videoHeight", original ? 1440 : 2160);
    if (!original) await expect(video).toHaveJSProperty("duration", 10);
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.currentTime)).toBeGreaterThan(0);
    await expect(page.getByRole("tab", { name: "3D tour" })).toHaveCount(name === "Parks" ? 0 : 1);

    await expect(clip).toHaveAttribute("aria-pressed", "true");
    const gallery = page.locator("[data-main-image]");
    const height = await gallery.evaluate((el) => el.clientHeight);
    await button(page, "Unmute film").click();
    await expect(video).toHaveJSProperty("muted", false);
    await button(page, "Show image 2 of 6").click();
    await expect(video).toBeHidden();
    await expect(video).toHaveJSProperty("paused", true);
    await expect(video).toHaveJSProperty("muted", true);
    await expect(gallery).toHaveJSProperty("clientHeight", height);
    await expect(button(page, "Show image 2 of 6")).toHaveAttribute("aria-pressed", "true");
    if (name !== "Delphine") {
      await button(page, "Show image 4 of 6").click();
      await expect(gallery.getByRole("img", { name: /view 4 of 6/ })).toHaveCSS("object-fit", "contain");
    }
    await clip.click();
    await expect(video).toHaveJSProperty("paused", false);
    await expect(thumbnails.getByRole("button", { pressed: true })).toHaveCount(1);
  });
}

test("switching Simone finishes replaces the film and restores muted playback", async ({ page }) => {
  await page.goto(simone);
  const video = film(page);
  await expect(button(page, "Show image 1 of 6")).toHaveAttribute("aria-pressed", "true");
  await button(page, "Show the Simone film").click();
  await expect(video).toHaveAttribute("src", "/films/simone-graphite.mp4");
  await button(page, "Unmute film").click();
  await expect(video).toHaveJSProperty("muted", false);
  await button(page, "Antique Gold").click();
  await expect(page.locator("#product-sku")).toHaveText("SKU P62686PC4");
  await expect(button(page, "Show image 1 of 6")).toHaveAttribute("aria-pressed", "true");
  await button(page, "Show the Simone film").click();
  await expect(video).toHaveAttribute("src", "/films/simone-antique.mp4");
  await expect(video).toHaveJSProperty("muted", true);
  await button(page, "Open full view").click();
  await expect(page.getByRole("dialog")).toContainText("King Bed · Antique Gold");
  await button(page, "Close full view").click();
  await button(page, "Graphite Grey").click();
  await expect(page.locator("#product-sku")).toHaveText("SKU P62687PC4");
  await expect(button(page, "Show image 1 of 6")).toHaveAttribute("aria-pressed", "true");
  await button(page, "Show the Simone film").click();
  await expect(video).toHaveAttribute("src", "/films/simone-graphite.mp4");
  await expect(video).toHaveJSProperty("muted", true);
});

test.describe("Touch gallery", () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });

  test("the full gallery stage pauses and resumes on a tablet", async ({ page }) => {
    await page.setViewportSize({ width: 768, height: 1024 });
    await page.goto(parks);
    await button(page, "Show the Parks film").tap();
    const video = film(page);
    const band = page.getByRole("group", { name: /Parks .* detail film/ });
    await expect(video).toHaveJSProperty("paused", false);
    const strip = (await band.boundingBox())!;
    await page.touchscreen.tap(strip.x + 30, strip.y + 20);
    await expect(video).toHaveJSProperty("paused", true);
    await page.touchscreen.tap(strip.x + strip.width - 30, strip.y + 20);
    await expect(video).toHaveJSProperty("paused", false);
  });

  test("the inline film fills the gallery and opens the same video in portrait full view", async ({ page }) => {
    await page.goto(hamilton);
    await button(page, "Show the Hamilton film").tap();
    const video = film(page);
    await expect(video).toHaveAttribute("src", "/films/hamilton-mobile.mp4");
    await expect(video).toHaveJSProperty("videoWidth", 1920, { timeout: 15000 });
    await expect(video).toHaveJSProperty("videoHeight", 1080);
    const stage = page.locator("[data-main-image]");
    await expect(video).toBeVisible();
    expect(await video.boundingBox()).toEqual(await stage.boundingBox());
    await expect(video).toHaveCSS("object-fit", "contain");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await button(page, "Unmute film").tap();
    await button(page, "Pause motion").tap();
    await expect(video).toHaveJSProperty("paused", true);
    const element = await video.elementHandle();
    const time = await video.evaluate((v: HTMLVideoElement) => v.currentTime);
    const expand = button(page, "Open full view");
    await expand.press("Enter");
    const viewer = page.getByRole("dialog", { name: "Hamilton Dining Table full view" });
    await expect(viewer).toBeVisible();
    await expect(button(page, "Close full view")).toBeFocused();
    expect(await viewer.locator("video").evaluate((v, inline) => v === inline, element)).toBe(true);
    await expect(video).toHaveJSProperty("muted", false);
    await expect(video).toHaveJSProperty("currentTime", time);
    await expect(video).toHaveCSS("object-fit", "contain");
    await viewer.getByRole("button", { name: "Fill screen" }).tap();
    await expect(video).toHaveCSS("object-fit", "cover");
    await viewer.getByRole("button", { name: "Fit video" }).tap();
    await viewer.getByRole("button", { name: "Mute film" }).click();
    await page.keyboard.press("Escape");
    await expect(viewer).toHaveCount(0);
    await expect(expand).toBeFocused();
    await expect(video).toHaveJSProperty("paused", true);
    await expect(video).toHaveJSProperty("muted", true);
    await button(page, "Resume motion").tap();
    await expect(video).toHaveJSProperty("paused", false);
  });

  test("blocked autoplay can be started by touch and returning to the film is silent", async ({ page }) => {
    await page.addInitScript(() => {
      const play = HTMLMediaElement.prototype.play;
      HTMLMediaElement.prototype.play = function () {
        HTMLMediaElement.prototype.play = play;
        return Promise.reject(new DOMException("Autoplay blocked", "NotAllowedError"));
      };
    });
    await page.goto(parks);
    await button(page, "Show the Parks film").tap();
    const video = film(page);
    await expect(button(page, "Resume motion")).toBeVisible();
    await button(page, "Unmute film").tap();
    await expect(video).toHaveJSProperty("muted", false);
    await expect(video).toHaveJSProperty("paused", false);
    await page.evaluate(() => window.scrollTo({ top: document.body.scrollHeight, behavior: "instant" }));
    await expect(video).toHaveJSProperty("muted", true);
    await expect(video).toHaveJSProperty("paused", true);
    await page.evaluate(() => window.scrollTo({ top: 0, behavior: "instant" }));
    await expect(video).toHaveJSProperty("paused", false);
    await expect(video).toHaveJSProperty("muted", true);
  });
});

test("reduced motion waits for a decision and switching to another finish removes the film", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(maya);
  await button(page, "Show the Maya film").click();
  const video = film(page);
  await expect(video).toHaveJSProperty("paused", true);
  await expect(video).not.toHaveAttribute("src", /.+/);
  await button(page, "Resume motion").click();
  await expect(video).toHaveJSProperty("paused", false);
  await button(page, "Cream").click();
  await expect(video).toHaveCount(0);
  await expect(button(page, "Show image 1 of 6")).toHaveAttribute("aria-pressed", "true");
  await button(page, "Grey").click();
  await expect(video).toHaveJSProperty("muted", true);
  await expect(video).toHaveJSProperty("paused", true);
  await expect(button(page, "Show the Maya film")).toHaveAttribute("aria-pressed", "false");
});

test("a missing film leaves zoom, photographs and buying controls intact", async ({ page }) => {
  await page.route("**/films/parks.mp4", (route) => route.abort());
  const failed = page.waitForEvent("requestfailed", (request) => request.url().endsWith("/films/parks.mp4"));
  await page.goto(parks);
  await button(page, "Show the Parks film").click();
  await failed;
  await expect(button(page, "Show the Parks film")).toHaveCount(0);
  await expect(button(page, "Show image 1 of 6")).toHaveAttribute("aria-pressed", "true");
  await button(page, "Enlarge Parks Console Table photograph").click();
  await button(page, "Next photograph").click();
  await button(page, "Close photographs").click();
  await expect(button(page, "Show image 2 of 6")).toHaveAttribute("aria-pressed", "true");
  await button(page, "Add to bag").click();
  await expect(page.getByTestId("bag-count")).toHaveText("1");
});

test("gallery arrows include the film and zoom steps only through photographs", async ({ page }) => {
  await page.goto(delphine);
  const video = film(page);
  const selected = (i: number) => expect(button(page, `Show image ${i} of 6`)).toHaveAttribute("aria-pressed", "true");
  await selected(1);
  await button(page, "Next gallery item").click();
  await expect(button(page, "Show the Delphine film")).toHaveAttribute("aria-pressed", "true");
  await expect(video).toHaveJSProperty("paused", false);
  await page.keyboard.press("ArrowRight");
  await selected(2);
  await expect(video).toHaveJSProperty("paused", true);
  await expect(video).toBeHidden();
  await button(page, "Enlarge Delphine Sofa photograph").click();
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("Escape");
  await selected(1);
  await button(page, "Previous gallery item").click();
  await selected(6);
  await button(page, "Next gallery item").click();
  await selected(1);
});
