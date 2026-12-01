import { readFileSync } from "node:fs";
import { join } from "node:path";
import { planShopCatalogueAdjustments } from "./catalogue-adjustments";

test("the storefront uses the same catalogue adjustment list as commerce", () => {
  const commerce = readFileSync(join(__dirname, "catalogue-adjustments.ts"), "utf8");
  const web = readFileSync(join(__dirname, "../../web/src/lib/catalogue-adjustments.ts"), "utf8");
  expect(web).toBe(commerce);
});

test("plans a recoverable draft for Stone Chair and Thera, and an Armchairs shelf for Swank and Winslet", () => {
  const changes = planShopCatalogueAdjustments([
    { id: "prod_stone", title: "Stone Chair", handle: "firstout-d6343a1f-80eb-491e-9443-d361905c097c", status: "published", collection_id: "pcol_sale", metadata: { shop_subcategory: "Armchairs" } },
    { id: "prod_thera", title: "  Thera Dining Chair  ", handle: "other", external_id: "firstout-79fd64a4-fe55-42b6-985b-f34950f31c6a", status: "published", metadata: {} },
    { id: "prod_swank", title: "Swank Chair", handle: "firstout-group-1264ca15-15cc-50e6-8bda-9cf667b1f203", status: "published", metadata: { shop_subcategory: "Sofas" } },
    { id: "prod_winslet", title: "Renamed by staff", external_id: "FIRSTOUT-GROUP-F540C58B-6105-5398-958C-A2ECB436CA84", status: "published", metadata: { shop_subcategory: "Sofas" } },
    { id: "prod_kidman", title: "Kidman Corner Sofa", handle: "firstout-group-d61c4b39-c9bc-5bbb-8997-f66d71f8dbb5", status: "published", metadata: { shop_subcategory: "Sofas" } },
    { id: "prod_done_stone", title: "Stone Chair", status: "draft", collection_id: null },
    { id: "prod_done_swank", title: "Swank Chair", status: "published", metadata: { shop_subcategory: " Armchairs " } },
  ]);

  expect(changes).toEqual([
    { id: "prod_stone", title: "Stone Chair", handle: "firstout-d6343a1f-80eb-491e-9443-d361905c097c", action: "withdraw", already: false, detail: "status published, collection pcol_sale → draft, no collection" },
    { id: "prod_thera", title: "Thera Dining Chair", handle: "other", action: "withdraw", already: false, detail: "status published → draft, no collection" },
    { id: "prod_swank", title: "Swank Chair", handle: "firstout-group-1264ca15-15cc-50e6-8bda-9cf667b1f203", action: "armchairs", already: false, detail: "shelf Sofas → Armchairs" },
    { id: "prod_winslet", title: "Renamed by staff", handle: "FIRSTOUT-GROUP-F540C58B-6105-5398-958C-A2ECB436CA84", action: "armchairs", already: false, detail: "shelf Sofas → Armchairs" },
    { id: "prod_done_stone", title: "Stone Chair", handle: null, action: "withdraw", already: true, detail: "already a draft with no collection" },
    { id: "prod_done_swank", title: "Swank Chair", handle: null, action: "armchairs", already: true, detail: "already on the Armchairs shelf" },
  ]);
});
