import { expect, test, type Page } from "@playwright/test";

const products = {
  Hamilton: "/product/455a6170-43a3-4808-b3d2-1681d70a3782",
  Maya: "/product/e0b625e6-494b-4b0c-96e8-04524f742258",
  Parks: "/product/853f5295-1d16-4e50-b9af-96116c9e89dd",
  Delphine: "/product/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa",
};

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const film = (page: Page) => page.locator("[data-main-image] video");

test.skip(process.env.STOREFRONT_TEST_PRODUCT_FILMS !== "true", "Seed the Medusa fixture with STOREFRONT_TEST_PRODUCT_FILMS=true");

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("storefront-analytics-consent-v1", "rejected"));
});

for (const [name, path] of Object.entries(products)) {
  test(`${name} plays only its own muted 1440p film and keeps the original six photographs`, async ({ page }) => {
    await page.goto(path);
    const video = film(page);
    await expect(video).toHaveCount(1);
    await expect(video).toHaveAttribute("src", "/films/" + name.toLowerCase() + ".mp4");
    await expect(video).toHaveJSProperty("muted", true);
    await expect(video).toHaveJSProperty("playsInline", true);
    await expect(video).toHaveJSProperty("loop", true);
    await expect(video).toHaveJSProperty("controls", false);
    await expect(video).toHaveJSProperty("videoWidth", 2560, { timeout: 15000 });
    await expect(video).toHaveJSProperty("videoHeight", 1440);
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.currentTime)).toBeGreaterThan(0);
    await expect(page.getByRole("button", { name: /Explore .* in 3D/ })).toHaveCount(name === "Delphine" ? 1 : 0);

    const thumbnails = page.getByRole("group", { name: "Product images" });
    await expect(thumbnails.getByRole("button")).toHaveCount(7);
    const ribbon = button(page, `Show the ${name} film`);
    await expect(ribbon).toHaveAttribute("aria-pressed", "true");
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
    await ribbon.click();
    await expect(video).toHaveJSProperty("paused", false);
    await expect(thumbnails.getByRole("button", { pressed: true })).toHaveCount(1);
  });
}

test.describe("Touch gallery", () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });

  test("both outside panels pause and resume on a tablet", async ({ page }) => {
    await page.setViewportSize({ width: 768, height: 1024 });
    await page.goto(products.Parks);
    const video = film(page);
    const band = page.getByRole("group", { name: /Parks .* detail film/ });
    await expect(video).toHaveJSProperty("paused", false);
    const strip = (await band.boundingBox())!;
    await page.touchscreen.tap(strip.x + 30, strip.y + 20);
    await expect(video).toHaveJSProperty("paused", true);
    await page.touchscreen.tap(strip.x + strip.width - 30, strip.y + 20);
    await expect(video).toHaveJSProperty("paused", false);
  });

  test("motion visits all three positions and opens the same video in portrait full view", async ({ page }) => {
    await page.goto(products.Hamilton);
    const video = film(page);
    const band = page.getByRole("group", { name: /Hamilton .* detail film/ });
    for (const slot of [0, 1, 2, 0]) {
      await expect(band).toHaveAttribute("data-slot", String(slot), { timeout: 10000 });
      await expect.poll(async () => {
        const strip = (await band.boundingBox())!;
        return ((await video.boundingBox())!.x - strip.x) / strip.width;
      }).toBeCloseTo(slot * 0.27, 1);
    }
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
    await page.goto(products.Parks);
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
  await page.goto(products.Maya);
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
  await expect(button(page, "Show the Maya film")).toHaveAttribute("aria-pressed", "true");
});

test("a missing film leaves zoom, photographs and buying controls intact", async ({ page }) => {
  await page.route("**/films/parks.mp4", (route) => route.abort());
  const failed = page.waitForEvent("requestfailed", (request) => request.url().endsWith("/films/parks.mp4"));
  await page.goto(products.Parks);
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

test("zoom pauses Delphine without losing the film, and stepping selects the original photo index", async ({ page }) => {
  await page.goto(products.Delphine);
  const video = film(page);
  await expect(video).toHaveJSProperty("paused", false);
  await button(page, "Enlarge Delphine Sofa photograph").click();
  await expect(video).toHaveJSProperty("paused", true);
  await button(page, "Close photographs").click();
  await expect(video).toHaveJSProperty("paused", false);
  await button(page, "Enlarge Delphine Sofa photograph").click();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Escape");
  await expect(button(page, "Show image 5 of 6")).toHaveAttribute("aria-pressed", "true");
  await expect(video).toBeHidden();
});
