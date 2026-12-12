import { expect, test, type Page } from "@playwright/test";

const sofa = "/product/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const chair = "/product/firstout-group-bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const table = "/product/firstout-group-cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const room = (page: Page) => page.frameLocator('iframe[title="Interactive Delphine lounge"]');
const explore = (page: Page) => page.getByRole("button", { name: /Explore .* in 3D/ });
const mode = (page: Page) => page.getByRole("switch", { name: "Fine detail" });

test.skip(
  process.env.STOREFRONT_TEST_ROOM !== "true",
  "Start the Medusa fixture with STOREFRONT_TEST_ROOM=true",
);
test.use({ launchOptions: { args: ["--enable-unsafe-swiftshader"] } });

test("the setting opens on demand and a pin links to the pictured finish", async ({ page }) => {
  const requests: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname.startsWith("/room/")) requests.push(request.url());
  });
  await page.goto(sofa);
  await expect(page.getByRole("button", { name: "Show image 4 of 6" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  expect(requests).toEqual([]);
  await explore(page).click();
  await expect(mode(page)).toBeEnabled({ timeout: 20000 });
  await expect(mode(page)).not.toBeChecked();
  const viewer = room(page);
  await viewer.locator('[data-id="biles"]').click();
  await expect(viewer.locator("#product")).toContainText("View product");
  await viewer.locator("#product").click();
  await expect(page).toHaveURL(new RegExp(chair + "[?]variant=variant_P62673$"));
  await expect(page.locator("#product-sku")).toContainText("P62673");
  await page.goBack();
  await expect(page).toHaveURL(new RegExp(sofa + "$"));
});

test("mobile retains the finish, photo and quantity after a quality switch and Back", async ({ page }) => {
  test.setTimeout(90000);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(table + "?variant=variant_P61350");
  await page.getByRole("button", { name: "Reject optional analytics" }).click();
  await expect(page.getByText("Room shows Kinita in silver.")).toBeVisible();
  const photo = page.getByRole("button", { name: "Show image 2 of 6" });
  await photo.click();
  await page.getByRole("button", { name: "Increase Quantity" }).click();
  await explore(page).click();
  const viewer = room(page);
  await expect(mode(page)).toBeEnabled({ timeout: 20000 });
  await viewer.locator("#evening").click();
  await viewer.locator('[data-view="pieces"]').last().click();
  await expect(viewer.locator("#name")).toHaveText("Kinita Coffee Table");
  await mode(page).click();
  await expect(viewer.locator('body[data-mode="fine"][data-ready="true"]')).toBeVisible({ timeout: 40000 });
  await expect(viewer.locator("#evening")).toHaveAttribute("aria-pressed", "true");
  await expect(viewer.locator("#name")).toHaveText("Kinita Coffee Table");
  await page.getByRole("button", { name: "Back to Kinita" }).click();
  await expect(explore(page)).toBeFocused();
  await expect(photo).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("#product-sku")).toContainText("P61350");
  await expect(page.getByLabel("Quantity: 2")).toBeVisible();
  await page.goForward();
  await expect(mode(page)).toBeEnabled({ timeout: 20000 });
  await expect(mode(page)).not.toBeChecked();
  await page.goBack();
  await expect(page.locator("iframe")).toHaveCount(0);
  await page.getByRole("button", { name: "Add to bag" }).click();
  await expect(page.getByTestId("bag-count")).toHaveText("2");
});

test("WebGL failure leaves a browsable gallery and a way back", async ({ page }) => {
  await page.addInitScript(() => {
    const getContext = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (
      this: HTMLCanvasElement,
      ...args: Parameters<typeof getContext>
    ) {
      return args[0] === "webgl2" ? null : getContext.apply(this, args);
    } as typeof getContext;
  });
  await page.goto(chair);
  await explore(page).click();
  const viewer = room(page);
  await expect(viewer.locator("#stills")).toBeVisible({ timeout: 15000 });
  await viewer.locator("#nextShot").click();
  await expect(viewer.locator("#shotTitle")).toHaveText("The Delphine lounge");
  await viewer.locator("#stills .dismiss").click();
  await expect(mode(page)).toBeHidden();
  await page.getByRole("button", { name: "Back to Biles" }).click();
  await expect(explore(page)).toBeVisible();
});

test("unrelated products keep their first photograph and standard gallery", async ({ page }) => {
  await page.goto("/product/11111111-1111-4111-8111-111111111111");
  await expect(page.getByRole("button", { name: "Show image 1 of 2" })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(explore(page)).toHaveCount(0);
});
