import { expect, test, type Locator, type Page } from "@playwright/test";

const sofa = "/product/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const chair = "/product/firstout-group-bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const button = (scope: Page | Locator, name: string) => scope.getByRole("button", { name, exact: true });
const tour = (page: Page) => page.getByRole("region", { name: "Inside Delphine" });

test.skip(
  process.env.STOREFRONT_TEST_ROOM !== "true",
  "Start the Medusa fixture with STOREFRONT_TEST_ROOM=true",
);

async function visitSofa(page: Page) {
  await page.goto(sofa);
  await button(page, "Reject optional analytics").click();
}

test("the product keeps its gallery and quantity while the shopper explores the six sections", async ({ page }) => {
  const movies: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.match(/^\/delphine-flow\/.*\.mp4$/)) movies.push(request.url());
  });
  await visitSofa(page);
  const photo = button(page, "Show image 2 of 6");
  await photo.click();
  await button(page, "Increase Quantity").click();
  expect(movies).toEqual([]);

  const flow = tour(page);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  await expect(flow.getByRole("heading", { name: "The chaise" })).toBeInViewport();
  await expect(button(flow, "01 Chaise")).toHaveAttribute("aria-pressed", "true");
  await button(flow, "Bolster").first().click();
  await expect(flow.getByText(/slim roll/i)).toBeVisible();
  await button(flow, "Assemble this section").click();
  await expect(button(flow, "Separate this section")).toBeVisible();
  await button(flow, "Enlarge the chaise").click();
  await button(page.getByRole("dialog"), "Close enlargement").click();

  await page.evaluate(() => window.scrollBy({ top: innerHeight, behavior: "instant" }));
  await expect(button(flow, "02 Long seat")).toHaveAttribute("aria-pressed", "true");
  for (const name of ["03 Corner", "04 Centre seat", "05 Open seat", "06 Table"]) {
    await button(flow, name).click();
    await expect(button(flow, name)).toHaveAttribute("aria-pressed", "true");
  }
  await expect(flow.getByRole("heading", { name: "The inset table" })).toBeInViewport();
  await button(flow, "07 Finale").click();
  await button(flow, "Pause assembly").click();
  await expect.poll(() => flow.locator("video").evaluate((v: HTMLVideoElement) => v.videoWidth)).toBeGreaterThanOrEqual(1920);
  expect(movies.length).toBeGreaterThan(0);
  const progress = flow.getByRole("slider", { name: "Sofa assembly progress" });
  await progress.press("Home");
  await expect(progress).toHaveValue("0");
  await progress.press("End");
  await button(flow, "Replay assembly").click();
  await expect(button(flow, "Pause assembly")).toBeVisible();
  await expect(button(flow, "Replay assembly")).toBeVisible({ timeout: 10000 });

  await button(flow, "View in room").click();
  const room = page.getByRole("dialog", { name: "The Delphine Lounge" });
  await button(room, "Back to Delphine").click();
  await expect(room).toBeHidden();
  await expect(button(flow, "View in room")).toBeFocused();
  await expect(page.locator('[aria-label="Show image 2 of 6"]')).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByLabel("Quantity: 2", { exact: true })).toBeVisible();
  await button(flow, "Add 2 to bag").click();
  await expect(page.getByTestId("bag-count")).toHaveText("2");
});

test.describe("phone with reduced motion", () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

  test("the finale starts assembled and shoppers can skip to delivery", async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await visitSofa(page);
    const flow = tour(page);
    await page.getByRole("tab", { name: "Exploded view" }).tap();
    const finale = button(flow, "07 Finale");
    await expect(finale).toBeInViewport();
    await finale.tap();
    await expect(button(flow, "Replay assembly")).toBeInViewport();
    await expect(flow.getByRole("img", { name: "The complete Delphine sofa" })).toBeInViewport();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await button(page, "Delivery and returns").tap();
    await expect(page.getByRole("region", { name: "Delivery and returns" })).toBeInViewport();
  });
});

test("the finale holds the last HD video frame until the photo loads", async ({ page }) => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  await page.route("**/delphine-flow/finale.webp", async (route) => {
    await gate;
    await route.continue();
  });
  await visitSofa(page);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  const flow = tour(page);
  const clip = flow.locator("video");
  try {
    await button(flow, "07 Finale").click();
    await expect(button(flow, "Replay assembly")).toBeVisible({ timeout: 10000 });
    await expect(clip).toHaveJSProperty("ended", true);
    await expect(clip).toHaveCSS("opacity", "1");
  } finally {
    release();
  }
  await expect(clip).toHaveCSS("opacity", "0");
  await expect(flow.getByRole("img", { name: "The complete Delphine sofa" })).toBeVisible();
});

test("a failed final photo leaves the completed HD film visible", async ({ page }) => {
  await page.route("**/delphine-flow/finale.webp", (route) => route.abort());
  await visitSofa(page);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  const flow = tour(page);
  await button(flow, "07 Finale").click();
  await expect(button(flow, "Replay assembly")).toBeVisible({ timeout: 10000 });
  const image = flow.locator('img[src$="/finale.webp"]');
  await expect(image).toHaveJSProperty("complete", true);
  await expect(image).toHaveJSProperty("naturalWidth", 0);
  await button(flow, "07 Finale").click();
  await expect(flow.locator("video")).toHaveJSProperty("ended", true);
  await expect(flow.locator("video")).toHaveCSS("opacity", "1");
});

test("a missing finale movie leaves the assembled sofa and section controls available", async ({ page }) => {
  await page.route("**/delphine-flow/finale.mp4", (route) => route.abort());
  await visitSofa(page);
  const flow = tour(page);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  await button(flow, "07 Finale").click();
  await expect(flow.getByText(/Animation unavailable/i)).toBeVisible();
  const still = flow.getByRole("img", { name: "The complete Delphine sofa" });
  await expect(still).toBeInViewport();
  await still.evaluate((img: HTMLImageElement) => img.decode());
  await button(flow, "01 Chaise").click();
  await expect(flow.getByRole("heading", { name: "The chaise" })).toBeVisible();
});

test("other pieces in the same lounge keep the standard room gallery", async ({ page }) => {
  await page.goto(chair);
  await expect(page.getByRole("tab", { name: "3D tour" })).toBeVisible();
  await expect(page.getByRole("tab", { name: "Exploded view" })).toHaveCount(0);
  await expect(tour(page)).toHaveCount(0);
});

test("late media cannot undo an early request to assemble", async ({ page }) => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  await page.route("**/delphine-flow/chaise.mp4", async (route) => {
    await gate;
    await route.continue();
  });
  await visitSofa(page);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  const flow = tour(page);
  await button(flow, "Assemble this section").click();
  release();
  await expect.poll(() => flow.locator("video").evaluate((video: HTMLVideoElement) => video.readyState)).toBeGreaterThanOrEqual(1);
  await expect(flow.getByRole("img", { name: "The chaise, assembled" })).toBeVisible();
  await expect(button(flow, "Separate this section")).toBeVisible();
  await button(flow, "Separate this section").click();
  await expect.poll(() => flow.locator("video").evaluate((video: HTMLVideoElement) => video.ended)).toBe(true);
  await expect(button(flow, "Show Bolster")).toBeVisible();
});

test("the last Assemble frame stays visible while the joined photo is late", async ({ page }) => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  await page.route("**/delphine-flow/chaise-joined.webp", async (route) => {
    await gate;
    await route.continue();
  });
  await visitSofa(page);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  const flow = tour(page);
  const clip = flow.locator("video");
  const canvas = flow.locator("canvas[width='1920']");
  try {
    await flow.getByRole("img", { name: "The chaise, exploded view" }).evaluate((img: HTMLImageElement) => img.decode());
    await expect(clip).toHaveJSProperty("videoWidth", 1920);
    await button(flow, "Assemble this section").click();
    await expect(clip).toHaveCSS("opacity", "1");
    await expect(clip).toHaveJSProperty("paused", true);
    await expect(clip).toHaveCSS("opacity", "0");
    await expect(canvas).toBeVisible();
    // Being visible alone is insufficient. The pre-playback pose used to
    // reappear here until the new still arrived.
    const difference = await canvas.evaluate((surface: HTMLCanvasElement) => {
      const video = surface.parentElement!.querySelector("video")!;
      const sample = document.createElement("canvas");
      const ctx = sample.getContext("2d")!;
      const pixels = (source: CanvasImageSource) => {
        ctx.drawImage(source, 0, 0, 64, 64);
        return ctx.getImageData(0, 0, 64, 64).data;
      };
      const last = pixels(video);
      const held = pixels(surface);
      return held.reduce((sum, value, i) => sum + Math.abs(value - last[i]), 0) / held.length;
    });
    expect(difference).toBeLessThan(3);
  } finally {
    release();
  }
  await expect(canvas).toBeHidden();
});

test("denied playback uses a still and skipping to delivery avoids the other films", async ({ page }) => {
  const otherFilms: string[] = [];
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith("/delphine-flow/") && path.endsWith(".mp4") && !path.endsWith("chaise.mp4")) otherFilms.push(path);
  });
  await page.addInitScript(() => {
    HTMLMediaElement.prototype.play = () => Promise.reject(new DOMException("Playback blocked", "NotAllowedError"));
  });
  await visitSofa(page);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  const flow = tour(page);
  const clip = flow.locator("video");
  await expect.poll(() => clip.evaluate((video: HTMLVideoElement) => video.readyState)).toBeGreaterThanOrEqual(1);
  await button(flow, "Assemble this section").click();
  await expect(clip).toHaveCSS("opacity", "0");
  await expect(flow.getByRole("img", { name: "The chaise, assembled" })).toBeVisible();
  await button(flow, "Delivery and returns").click();
  await expect(page.getByRole("region", { name: "Delivery and returns" })).toBeInViewport();
  expect(otherFilms).toEqual([]);
});

test("the keyboard can reach the finale in landscape and zoom cancels automatic playback", async ({ page }) => {
  await page.setViewportSize({ width: 914, height: 412 });
  await visitSofa(page);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  const flow = tour(page);
  await button(flow, "01 Chaise").press("ArrowLeft");
  await expect(button(flow, "07 Finale")).toBeFocused();
  await expect(button(flow, "View in room")).toBeInViewport();
  await expect(button(flow, "Enlarge the complete sofa")).toBeInViewport();
  await button(flow, "Enlarge the complete sofa").click();
  const dialog = page.getByRole("dialog", { name: "Enlarged sofa diagram" });
  await button(dialog, "Zoom in").click();
  await expect(button(dialog, "Zoom out")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(button(flow, "Enlarge the complete sofa")).toBeFocused();
  await expect(button(flow, "Play assembly")).toBeVisible();
});

test("returning to the product mid-assembly releases the clip and permits a fresh visit", async ({ page }) => {
  await visitSofa(page);
  await button(page, "Show the Delphine film").click();
  await page.getByRole("tab", { name: "Exploded view" }).click();
  const galleryFilm = page.locator("[data-main-image] video");
  await expect(galleryFilm).toHaveJSProperty("paused", true);
  const flow = tour(page);
  const clip = flow.locator("video");
  await expect.poll(() => clip.evaluate((video: HTMLVideoElement) => video.readyState)).toBeGreaterThanOrEqual(1);
  await button(flow, "Assemble this section").click();
  await expect(clip).toHaveCSS("opacity", "1");
  await expect(clip).toHaveJSProperty("videoWidth", 1920);
  await button(flow, "Delphine Sofa product details").click();
  await expect(clip).toHaveCount(0);
  await expect(button(page, "Show the Delphine film")).toHaveAttribute("aria-pressed", "true");
  await expect(galleryFilm).toHaveJSProperty("paused", false);
  await page.getByRole("tab", { name: "Exploded view" }).click();
  await expect(button(flow, "Show Bolster")).toBeVisible();
  await expect(clip).toHaveCSS("opacity", "0");
});

test.describe("phone scrubbing", () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

  test("scrolling and reversing draw intermediate poses without seeking through a movie", async ({ page }) => {
    // Reverse before the joined still is ready. The original HD image must
    // replace the scrub canvas even when the intervening source never loaded.
    let release!: () => void;
    const pending = new Promise<void>((resolve) => { release = resolve; });
    await page.route("**/delphine-flow/chaise-joined.webp", async (route) => {
      await pending;
      await route.continue();
    });
    const packs: string[] = [];
    page.on("request", (request) => {
      const path = new URL(request.url()).pathname;
      if (/\/delphine-flow\/.*-hd-\d+\.bin$/.test(path)) packs.push(path);
    });
    await visitSofa(page);
    expect(packs).toEqual([]);
    await page.getByRole("tab", { name: "Exploded view" }).tap();
    const flow = tour(page);
    await button(flow, "01 Chaise").tap();
    const video = flow.locator("video");
    await expect.poll(() => video.evaluate((v: HTMLVideoElement) => v.readyState)).toBeGreaterThanOrEqual(1);
    await video.evaluate((v) => v.addEventListener("seeking", () => v.setAttribute("data-sought", "true")));
    const frame = flow.locator("canvas[data-frame]");
    const scrubTo = async (position: number) => flow.evaluate((region, pos) => {
      const panel = region.firstElementChild as HTMLElement;
      const start = region.getBoundingClientRect().top - parseFloat(getComputedStyle(panel).top);
      window.scrollBy({ top: start + panel.offsetHeight * pos, behavior: "instant" });
    }, position);
    try {
      await scrubTo(.33);
      await expect(frame).toBeVisible();
      await expect(frame).toHaveAttribute("width", "1920");
      await expect(frame).toHaveAttribute("height", "1990");
      await expect(frame).toHaveAttribute("data-frame", /^\d+$/);
      await expect.poll(async () => Number(await frame.getAttribute("data-frame"))).toBeGreaterThan(40);
      await button(flow, "01 Chaise").tap();
      await expect(button(flow, "Show Bolster")).toBeVisible();
      await expect(frame).toBeHidden();
    } finally {
      release();
    }
    await scrubTo(.33);
    await expect(frame).toBeVisible();
    await expect.poll(async () => Number(await frame.getAttribute("data-frame"))).toBeGreaterThan(40);
    await scrubTo(.18);
    await expect.poll(async () => Number(await frame.getAttribute("data-frame"))).toBeLessThan(12);
    await expect(video).not.toHaveAttribute("data-sought", "true");
    expect(packs.length).toBeGreaterThan(0);
    expect(packs.every((url) => url.includes("/chaise-"))).toBe(true);
    await scrubTo(.7);
    await expect(button(flow, "02 Long seat")).toHaveAttribute("aria-pressed", "true");
    await expect(frame).toBeVisible();
    await scrubTo(0);
    await expect(button(flow, "Show Bolster")).toBeVisible();
  });

  test("the preloaded pose covers a delayed HD image at the chapter seam", async ({ page }) => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    await page.route("**/delphine-flow/long-seat-joined.webp", async (route) => {
      await gate;
      await route.continue();
    });
    await visitSofa(page);
    await page.getByRole("tab", { name: "Exploded view" }).tap();
    const flow = tour(page);
    const frame = flow.locator("canvas[data-frame]");
    try {
      await flow.evaluate((region) => {
        const panel = region.firstElementChild as HTMLElement;
        const start = region.getBoundingClientRect().top - parseFloat(getComputedStyle(panel).top);
        window.scrollBy({ top: start + panel.offsetHeight * .51, behavior: "instant" });
      });
      await expect(button(flow, "02 Long seat")).toHaveAttribute("aria-pressed", "true");
      await expect(frame).toHaveAttribute("data-frame", "71");
      await expect(frame).toHaveAttribute("width", "1920");
      await expect(frame).toBeVisible();
    } finally {
      release();
    }
    await expect(frame).toBeHidden();
    await expect(flow.getByRole("img", { name: "The long seat, assembled" })).toBeVisible();
  });

  test("a direct jump keeps artwork visible while both the still and frame packs are pending", async ({ page }) => {
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    await page.route(/delphine-flow\/corner.*\.(webp|bin)$/, async (route) => {
      await gate;
      await route.continue();
    });
    await visitSofa(page);
    await page.getByRole("tab", { name: "Exploded view" }).tap();
    const flow = tour(page);
    await flow.getByRole("img", { name: "The chaise, exploded view" }).evaluate((img: HTMLImageElement) => img.decode());
    const canvas = flow.locator("canvas[width='1920'][height='1990']");
    try {
      await button(flow, "03 Corner").tap();
      await expect(button(flow, "03 Corner")).toHaveAttribute("aria-pressed", "true");
      await expect(canvas).toBeVisible();
    } finally {
      release();
    }
    await expect(canvas).toBeHidden();
  });

  test("unavailable frame packs leave a readable still and working navigation", async ({ page }) => {
    await page.route(/chaise-hd-\d+\.bin$/, (route) => route.abort());
    await visitSofa(page);
    await page.getByRole("tab", { name: "Exploded view" }).tap();
    const flow = tour(page);
    await expect(flow).toBeFocused();
    await flow.evaluate((region) => {
      const frame = region.firstElementChild as HTMLElement;
      window.scrollBy({ top: frame.offsetHeight * .33, behavior: "instant" });
    });
    const still = flow.getByRole("img", { name: "The chaise, assembled" });
    await expect(still).toBeInViewport();
    await still.evaluate((img: HTMLImageElement) => img.decode());
    await expect(flow.locator("canvas[data-frame]")).toBeHidden();
    await button(flow, "02 Long seat").tap();
    await expect(button(flow, "02 Long seat")).toHaveAttribute("aria-pressed", "true");
  });
});
