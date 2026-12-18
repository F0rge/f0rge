import { expect, test, type Page } from "@playwright/test";

const hamilton = "/product/455a6170-43a3-4808-b3d2-1681d70a3782";
const maya = "/product/e0b625e6-494b-4b0c-96e8-04524f742258";
const open = (page: Page) => page.getByRole("tab", { name: "3D tour" });
const view = (page: Page, name: string | RegExp) => page.getByRole("button", { name, exact: true });

// Match the Delphine viewer's allowance for cold shader compilation in software WebGL.
const opening = { timeout: 40000 };
async function expectRender(page: Page, file: string) {
  const img = page.getByRole("dialog", { name: "Room renders" }).locator("img");
  await expect.poll(() => img.evaluate((image: HTMLImageElement) =>
    image.naturalWidth === 1800 ? new URL(image.src).pathname : null
  )).toBe("/room/studies/P62698PC2/" + file);
}

test.skip(process.env.STOREFRONT_TEST_PRODUCT_FILMS !== "true", "The product film fixture includes Hamilton and Maya");
test.use({ launchOptions: { args: ["--enable-unsafe-swiftshader"] } });
test.beforeEach(async ({ page }) => {
  test.setTimeout(90000);
  await page.addInitScript(() => localStorage.setItem("storefront-analytics-consent-v1", "rejected"));
});

test("rooms load on demand, link to the exact chair and open on that chair from its own page", async ({ page }) => {
  const assets: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.startsWith("/room/")) assets.push(request.url());
  });
  await page.goto(hamilton);
  await expect(open(page)).toBeVisible();
  expect(assets).toEqual([]);
  await expect(page.locator("canvas")).toHaveCount(0);
  await open(page).click();
  const tour = page.getByRole("dialog", { name: "Hamilton Dining Room" });
  await expect(view(page, "Room")).toHaveAttribute("aria-pressed", "true", opening);
  expect(assets.some(url => url.endsWith("/room/visibility/P62698PC2.bin"))).toBe(true);
  await view(page, "Floor plan").click();
  await expect(view(page, "Floor plan")).toHaveAttribute("aria-pressed", "true");
  await tour.locator("canvas").press("ArrowLeft");
  await view(page, "Zoom in").click();
  await view(page, "Reset camera").click();
  const chair = view(page, /Focus on Maya/);
  await chair.click();
  await expect(tour.getByRole("heading", { name: /Maya/ })).toBeFocused();
  await view(page, "Full view").click();
  await expect(chair).toHaveAttribute("aria-pressed", "true");
  await view(page, "View product").click();
  await expect(page).toHaveURL(new RegExp(maya + "[?]variant=variant_P62668X2$"));
  await expect(page.locator("#product-sku")).toContainText("P62668X2");
  await open(page).click();
  await expect(chair).toHaveAttribute("aria-pressed", "true", opening);
  await view(page, "Room").click();
  await view(page, "View product").click();
  await expect(page).toHaveURL(new RegExp(hamilton + "[?]variant=variant_P62698PC2$"));
});

test("mobile removes the tour on an unmodelled finish and can leave a lost WebGL context", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(maya);
  await view(page, "Cream").click();
  await expect(open(page)).toHaveCount(0);
  await view(page, "Grey").click();
  await open(page).click();
  await expect(view(page, "Floor plan")).toBeVisible(opening);
  await view(page, /Focus on Hamilton/).click();
  await page.locator("canvas").evaluate((canvas: HTMLCanvasElement) => {
    const extension = canvas.getContext("webgl2")?.getExtension("WEBGL_lose_context");
    if (!extension) throw new Error("Missing WebGL context loss extension");
    extension.loseContext();
  });
  await expect(page.getByText(/3D is unavailable/)).toBeVisible();
  await expect(view(page, "View product")).toBeVisible();
  await expect(page.getByRole("dialog").getByRole("status")).toContainText("Hamilton Dining Table");
  await view(page, "Render gallery").click();
  const renders = page.getByRole("dialog", { name: "Room renders" });
  await expectRender(page, "day.webp");
  await expect(view(page, "Explore in 3D")).toHaveCount(0);
  await page.keyboard.press("ArrowLeft");
  await expectRender(page, "companion.webp");
  await page.keyboard.press("Escape");
  await expect(renders).toBeHidden();
  await view(page, "Back to product").click();
  await expect(page.getByRole("tab", { name: "Gallery" })).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("canvas")).toHaveCount(0);
});

test("lighting, pins, detail cameras and photographs work in the expanded tour", async ({ page }) => {
  await page.goto(hamilton);
  await open(page).click();
  await expect(view(page, "Daylight")).toHaveAttribute("aria-pressed", "true", opening);
  await view(page, "Full view").click();
  const pins = view(page, /Focus on /);
  await expect(pins).toHaveCount(2);
  await view(page, "Hide product pins").click();
  await expect(pins).toHaveCount(0);
  const scene = page.locator("canvas");
  const daylight = await scene.screenshot();
  await view(page, "Evening").click();
  await expect(view(page, "Evening")).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator('[data-loading="true"]')).toHaveCount(0);
  expect((await scene.screenshot()).equals(daylight)).toBe(false);
  await view(page, "Show product pins").click();
  await view(page, "Pieces").click();
  await view(page, "Close-up").click();
  await expect(view(page, "Whole piece")).toHaveAttribute("aria-pressed", "true");
  await view(page, /Show photographs of Hamilton/).click();
  const photos = page.getByRole("dialog", { name: /Hamilton.*photographs/ });
  await expect(photos.locator("img")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(photos).toBeHidden();
  await view(page, "Whole piece").click();
  await view(page, "Close product details").click();
  await expect(scene).toBeFocused();
  await expect(view(page, "Evening")).toHaveAttribute("aria-pressed", "true");
  await expect(pins).toHaveCount(2);
  await view(page, "Render gallery").click();
  await page.keyboard.press("ArrowLeft");
  await view(page, "Explore in 3D").click();
  await expect(view(page, /Focus on Maya/)).toHaveAttribute("aria-pressed", "true");
  await expect(view(page, "Whole piece")).toBeVisible();
  await expect(view(page, "Daylight")).toHaveAttribute("aria-pressed", "true");
});

test("a failed lighting download leaves the 3D tour interactive", async ({ page }) => {
  await page.route("**/room/visibility/P62698PC2.bin", route => route.abort());
  await page.goto(hamilton);
  await open(page).click();
  await expect(view(page, "Room")).toHaveAttribute("aria-pressed", "true", opening);
  await view(page, /Focus on Maya/).click();
  await expect(page.getByRole("heading", { name: /Maya/ })).toBeFocused();
  await view(page, "Close-up").click();
  await expect(view(page, "Whole piece")).toBeVisible();
});

test("a device without WebGL skips a missing render and can still browse the room", async ({ page }) => {
  await page.route("**/P62698PC2/day.webp", (request) => request.abort());
  await page.setViewportSize({ width: 320, height: 568 });
  await page.addInitScript(() => {
    const getContext = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (
      this: HTMLCanvasElement,
      ...args: Parameters<typeof getContext>
    ) {
      return args[0] === "webgl2" ? null : getContext.apply(this, args);
    } as typeof getContext;
  });
  await page.goto(hamilton);
  await open(page).click();
  await expect(page.getByText(/3D is unavailable/)).toBeVisible();
  await view(page, "Full view").click();
  await view(page, "Render gallery").click();
  const renders = page.getByRole("dialog", { name: "Room renders" });
  await expectRender(page, "evening.webp");
  await view(page, "Next image").click();
  await expectRender(page, "detail.webp");
  await page.keyboard.press("Escape");
  await expect(renders).toBeHidden();
  await view(page, "Back to product").click();
  await expect(view(page, "Full view")).toBeFocused();
});

test("an unavailable bedside keeps the paired renders out of the Eva tour", async ({ page }) => {
  const renders: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.includes("/room/studies/")) renders.push(request.url());
  });
  await page.goto("/product/bca90658-de12-4937-9f14-16a53588174a");
  await open(page).click();
  await expect(view(page, "Room")).toBeVisible(opening);
  await expect(view(page, /Focus on /)).toHaveCount(1);
  await expect(view(page, "Render gallery")).toHaveCount(0);
  await view(page, /Show photographs of Eva/).click();
  await expect(page.getByRole("dialog", { name: /Eva.*photographs/ }).locator("img")).toBeVisible();
  expect(renders).toEqual([]);
});
