import { expect, test } from "@playwright/test";

const studies = [
  { id: "scarlett", name: "Scarlett", path: "c8d4e8d0-fbab-41fc-aea3-f2532ab4a7e3",
    first: "A turn towards the room", pin: "Low base", second: "Centre seat", finish: "Milan 104" },
  { id: "kidman", name: "Kidman", path: "firstout-group-d61c4b39-c9bc-5bbb-8997-f66d71f8dbb5",
    first: "Four soft curves", pin: "Round cushions", second: "Corner", finish: "Sand", other: "Taupe", otherSku: "P20302PC3" },
  { id: "simone", name: "Simone", path: "firstout-group-51632a5c-8dfc-55d5-9d12-b1e05f4ac5ee",
    first: "A fan of stitched lines", pin: "Central fan", second: "Surround", finish: "Graphite Grey", other: "Antique Gold", otherSku: "P62686PC4" },
];

test.skip(process.env.STOREFRONT_TEST_FLOW !== "true" || process.env.STOREFRONT_TEST_ROOM !== "true",
  "Start the Medusa fixture with STOREFRONT_TEST_ROOM=true and STOREFRONT_TEST_FLOW=true");

for (const study of studies) {
  test.describe(study.name, () => {
    test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

    test("the illustrated finish keeps the gallery, reversible scroll and assembly finale", async ({ page }) => {
      const bad: string[] = [];
      const loaded: string[] = [];
      page.on("response", (response) => {
        const path = new URL(response.url()).pathname;
        if (!path.includes("-flow/")) return;
        if (response.status() >= 400 || !path.startsWith("/" + study.id + "-flow/")) bad.push(path);
        loaded.push(path);
      });
      await page.goto("/product/" + study.path);
      const button = (name: string) => page.getByRole("button", { name, exact: true });
      await button("Reject optional analytics").tap();
      const entry = page.getByRole("tab", { name: "Exploded view" });
      await expect(entry).toBeVisible();
      const photo = button("Show image 2 of 6");
      await photo.tap();
      expect(loaded.filter((path) => /\.(mp4|bin)$/.test(path))).toEqual([]);
      await entry.tap();
      const tour = page.getByRole("region", { name: "Inside " + study.name });
      await expect(tour.getByRole("heading", { name: study.first })).toBeInViewport();
      await expect(tour.getByText(study.finish, { exact: false }).last()).toBeVisible();
      await button("Show " + study.pin).tap();
      await expect(button(study.pin)).toHaveAttribute("aria-pressed", "true");
      const scrub = (step: number) => tour.evaluate((region, pos) => {
        const frame = region.firstElementChild as HTMLElement;
        const top = region.getBoundingClientRect().top - parseFloat(getComputedStyle(frame).top);
        window.scrollBy({ top: top + frame.offsetHeight * pos, behavior: "instant" });
      }, step);
      const canvas = tour.locator("canvas[data-frame]");
      await scrub(.34);
      await expect(canvas).toBeVisible();
      await expect(canvas).toHaveAttribute("width", "1920");
      await expect(canvas).toHaveAttribute("height", "1920");
      await expect(canvas).toHaveAttribute("data-frame", /^\d+$/);
      await expect(tour.locator("video")).toHaveJSProperty("videoWidth", 1920);
      expect(loaded.some((path) => path.endsWith(".bin"))).toBe(true);
      await expect.poll(async () => Number(await canvas.getAttribute("data-frame"))).toBeGreaterThan(35);
      await scrub(.18);
      await expect.poll(async () => Number(await canvas.getAttribute("data-frame"))).toBeLessThan(12);
      await scrub(1);
      await expect(button("02 " + study.second)).toHaveAttribute("aria-pressed", "true");
      await button("Assemble this section").tap();
      await expect(button("Separate this section")).toBeInViewport();
      await button("04 Finale").tap();
      await expect(button("Replay assembly")).toBeInViewport({ timeout: 15000 });
      await expect(tour.getByRole("slider")).toHaveValue("1000");
      await expect.poll(() => tour.locator("video").evaluate((v: HTMLVideoElement) => v.videoWidth)).toBeGreaterThanOrEqual(1920);
      await expect(button("View in room")).toBeVisible();
      await page.getByRole("tab", { name: "Gallery" }).tap();
      await expect(page.locator("[data-main-image]")).toBeInViewport();
      await expect(photo).toHaveAttribute("aria-pressed", "true");
      expect(bad).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    });

    if (study.other) test("switching finishes removes the exploded view and keeps the 3D tour", async ({ page }) => {
      await page.goto("/product/" + study.path + "?variant=variant_" + study.otherSku);
      await page.getByRole("button", { name: "Reject optional analytics" }).tap();
      const entry = page.getByRole("tab", { name: "Exploded view" });
      const picker = page.locator("[data-variant-option]");
      await expect(page.getByRole("tab", { name: "3D tour" })).toBeVisible();
      await expect(picker.getByText(study.other!, { exact: true })).toBeVisible();
      await expect(entry).toHaveCount(0);
      await expect(page.locator("#inside-" + study.id)).toHaveCount(0);
      await picker.getByText(study.finish, { exact: true }).tap();
      await expect(entry).toBeVisible();
      await entry.tap();
      await expect(page.locator("#inside-" + study.id)).toBeVisible();
      await picker.getByText(study.other!, { exact: true }).tap();
      await expect(entry).toHaveCount(0);
      await expect(page.locator("#inside-" + study.id)).toHaveCount(0);
      await picker.getByText(study.finish, { exact: true }).tap();
      await expect(entry).toBeVisible();
    });
  });
}

test.describe("short phone", () => {
  test.use({ viewport: { width: 320, height: 568 }, isMobile: true, hasTouch: true });

  test("the Scarlett chaise pin stays clear of Assemble", async ({ page }) => {
    await page.goto("/product/" + studies[0].path);
    const tap = (name: string) => page.getByRole("button", { name, exact: true }).tap();
    await tap("Reject optional analytics");
    await page.getByRole("tab", { name: "Exploded view" }).tap();
    await tap("03 Chaise");
    await tap("Show Front edge");
    await expect(page.getByRole("button", { name: "Front edge", exact: true })).toHaveAttribute("aria-pressed", "true");
  });
});
