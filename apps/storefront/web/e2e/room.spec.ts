import { expect, test, type Page } from "@playwright/test";

const sofa = "/product/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const chair = "/product/firstout-group-bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const table = "/product/firstout-group-cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const room = (page: Page) => page.frameLocator('iframe[title="Interactive Delphine lounge"]');
const explore = (page: Page) => page.getByRole("tab", { name: "3D tour" });
const expand = (page: Page) => page.getByRole("button", { name: "Full view", exact: true });
const loader = (page: Page) => page.locator("dialog[open] [data-loading]");
async function ready(page: Page) {
  await expect(room(page).locator('body[data-ready="true"]')).toBeVisible({ timeout: 40000 });
  await expect(loader(page)).toHaveAttribute("data-loading", "false");
}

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
  await expect(page.getByRole("tab")).toHaveText(["Gallery", "3D tour", "Exploded view"]);
  await expect(page.getByRole("button", { name: "Show the Delphine film" })).toHaveAttribute("aria-pressed", "false");
  await expect(page.getByRole("img", { name: /Delphine Sofa.*view 1 of 6/ })).toBeVisible();
  expect(requests).toEqual([]);
  await explore(page).click();
  await expect(loader(page)).toHaveText("Opening the lounge…");
  await ready(page);
  expect(requests.some((url) => url.includes("/surface-"))).toBe(false);
  await expect(page.getByRole("switch", { name: "Fine detail" })).toHaveCount(0);
  await expand(page).click();
  const header = page.getByRole("dialog", { name: "The Delphine Lounge" });
  await expect(header.locator('img[src="/brand/dk-champagne.png"]').first()).toHaveCSS("height", "30px");
  const viewer = room(page);
  await viewer.locator('[data-id="biles"]').click();
  await expect(viewer.locator("#product")).toContainText("View product");
  await viewer.locator("#product").click();
  await expect(page).toHaveURL(new RegExp(chair + "[?]variant=variant_P62673$"));
  await expect(page.locator("#product-sku")).toContainText("P62673");
  await page.goBack();
  await expect(page).toHaveURL(new RegExp(sofa + "$"));
});

test("mobile shows Glass during view changes and keeps the selected finish, photo and quantity", async ({
  page,
}) => {
  test.setTimeout(90000);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(table + "?variant=variant_P61349");
  await page.getByRole("button", { name: "Reject optional analytics" }).click();
  const photo = page.getByRole("button", { name: "Show image 2 of 6" });
  await photo.click();
  await page.getByRole("button", { name: "Increase Quantity" }).click();
  await explore(page).click();
  await expect(page.getByText("The Delphine Lounge")).toBeVisible();
  const viewer = room(page);
  await ready(page);
  await expand(page).click();
  await expect(viewer.locator("header h1")).toHaveText("The Delphine Lounge");
  await expect(viewer.locator("header h1")).toHaveCSS("font-weight", "600");

  // A fast GPU may finish between assertions. Record the loader at the point
  // each transition starts, while the previous view is still on screen.
  const messages = await loader(page).evaluateHandle((element) => {
    const seen: string[] = [];
    new MutationObserver(() => {
      if (element.getAttribute("data-loading") === "true") seen.push(element.textContent ?? "");
    }).observe(element, { attributes: true, attributeFilter: ["data-loading"] });
    return seen;
  });
  await viewer.locator("#evening").click();
  await expect(viewer.locator("#evening")).toHaveAttribute("aria-pressed", "true");
  await ready(page);
  for (const view of ["plan", "room", "pieces"]) {
    await viewer.locator('button[data-view="' + view + '"]').click();
    await expect(viewer.locator("body")).toHaveAttribute("data-view", view);
    await ready(page);
  }
  expect(await messages.jsonValue()).toEqual([
    "Opening evening…",
    "Opening floor plan…",
    "Opening room…",
    "Opening pieces…",
  ]);
  await expect(viewer.locator("#evening")).toHaveAttribute("aria-pressed", "true");
  await expect(viewer.locator("#name")).toHaveText("Kinita Coffee Table");
  await expect(viewer.locator("#name")).toBeFocused();
  await page.getByRole("button", { name: "Back to Kinita" }).click();
  await expect(expand(page)).toBeFocused();
  await expect(page.locator('[aria-label="Show image 2 of 6"]')).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("#product-sku")).toContainText("P61349");
  await expect(page.getByLabel("Quantity: 2")).toBeVisible();
  await page.goForward();
  await ready(page);
  await viewer.locator("#gallery").click();
  await expect(viewer.locator("#visitShot")).toBeVisible();
  await viewer.locator("canvas").dispatchEvent("webglcontextlost");
  await expect(viewer.locator("#visitShot")).toBeHidden();
  await expect(viewer.locator("#stills")).toBeVisible();
  await viewer.locator("#stills .dismiss").click();
  await page.goBack();
  await page.getByRole("tab", { name: "Gallery" }).click();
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
  await expect(viewer.locator("#shotTitle")).toHaveText("The Delphine Lounge");
  await viewer.locator("#stills .dismiss").click();
  await expect(loader(page)).toBeHidden();
  await expand(page).click();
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

test("Back can cancel loading and a missing contact map offers the gallery on reopen", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(sofa);
  let release!: () => void;
  const blocked = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route("**/room/visibility-rug.webp", async (route) => {
    await blocked;
    await route.abort();
  });
  const requested = page.waitForRequest("**/room/visibility-rug.webp");
  await explore(page).click();
  await requested;
  await expect(loader(page)).toBeVisible();
  await expect(loader(page).locator("i").first()).toHaveCSS("animation-name", "none");
  await expand(page).click();
  await page.getByRole("button", { name: "Back to Delphine" }).click();
  await expect(expand(page)).toBeFocused();
  await page.getByRole("tab", { name: "Gallery" }).click();
  await expect(page.locator("iframe")).toHaveCount(0);
  release();
  await explore(page).click();
  await expect(room(page).locator("#stills")).toBeVisible({ timeout: 15000 });
  await expect(loader(page)).toBeHidden();
  await page.getByRole("tab", { name: "Gallery" }).click();
  await expect(page.locator("iframe")).toHaveCount(0);
});
