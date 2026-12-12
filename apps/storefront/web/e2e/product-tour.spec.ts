import { expect, test, type Page } from "@playwright/test";

const hamilton = "/product/455a6170-43a3-4808-b3d2-1681d70a3782";
const maya = "/product/e0b625e6-494b-4b0c-96e8-04524f742258";
const open = (page: Page) => page.getByRole("tab", { name: "3D tour" });
const view = (page: Page, name: string | RegExp) => page.getByRole("button", { name, exact: true });

test.skip(process.env.STOREFRONT_TEST_PRODUCT_FILMS !== "true", "The product film fixture includes Hamilton and Maya");
test.use({ launchOptions: { args: ["--enable-unsafe-swiftshader"] } });
test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("storefront-analytics-consent-v1", "rejected"));
});

test("rooms load on demand, link to the exact chair and open on that chair from its own page", async ({ page }) => {
  await page.goto(hamilton);
  await expect(page.locator("canvas")).toHaveCount(0);
  await open(page).click();
  const tour = page.getByRole("dialog", { name: "Hamilton Dining Room" });
  await expect(view(page, "Room")).toHaveAttribute("aria-pressed", "true", { timeout: 20000 });
  await view(page, "Above").click();
  await expect(view(page, "Above")).toHaveAttribute("aria-pressed", "true");
  await tour.locator("canvas").press("ArrowLeft");
  await view(page, "Zoom in").click();
  await view(page, "Reset camera").click();
  const chair = view(page, /Focus on Maya/);
  await chair.click();
  await view(page, "Full view").click();
  await expect(chair).toHaveAttribute("aria-pressed", "true");
  await view(page, "View product").click();
  await expect(page).toHaveURL(new RegExp(maya + "[?]variant=variant_P62668X2$"));
  await expect(page.locator("#product-sku")).toContainText("P62668X2");
  await open(page).click();
  await expect(chair).toHaveAttribute("aria-pressed", "true", { timeout: 20000 });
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
  await expect(view(page, "Above")).toBeVisible({ timeout: 20000 });
  await page.locator("canvas").dispatchEvent("webglcontextlost");
  await expect(page.getByText(/3D is unavailable/)).toBeVisible();
  await view(page, "Back to product").click();
  await expect(page.getByRole("tab", { name: "Gallery" })).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("canvas")).toHaveCount(0);
});
