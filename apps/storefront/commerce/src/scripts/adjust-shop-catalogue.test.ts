import { ContainerRegistrationKeys } from "@medusajs/framework/utils";
import { updateProductsWorkflow } from "@medusajs/medusa/core-flows";
import adjustShopCatalogue from "./adjust-shop-catalogue";

jest.mock("@medusajs/medusa/core-flows", () => ({ updateProductsWorkflow: jest.fn() }));

const rows = [
  { id: "prod_stone", title: "Stone Chair", handle: "firstout-d6343a1f-80eb-491e-9443-d361905c097c", status: "published", collection_id: "pcol_sale", metadata: { shop_subcategory: "Armchairs" } },
  { id: "prod_thera", title: "Thera Dining Chair", handle: "firstout-79fd64a4-fe55-42b6-985b-f34950f31c6a", status: "draft", collection_id: null, metadata: {} },
  { id: "prod_swank", title: "Swank Chair", handle: "firstout-group-1264ca15-15cc-50e6-8bda-9cf667b1f203", status: "published", metadata: { shop_subcategory: "Sofas" } },
  { id: "prod_winslet", title: "Winslet Swivel Chair", handle: "firstout-group-f540c58b-6105-5398-958c-a2ecb436ca84", status: "published", metadata: { shop_subcategory: "Armchairs" } },
  { id: "prod_kidman", title: "Kidman Corner Sofa", handle: "firstout-group-d61c4b39-c9bc-5bbb-8997-f66d71f8dbb5", status: "published", metadata: { shop_subcategory: "Sofas" } },
];

function harness() {
  const info = jest.fn();
  const error = jest.fn();
  const run = jest.fn(async ({ input }: { input: { selector: { id: string }; update: { status?: string; metadata?: object } } }) => {
    const row = rows.find((candidate) => candidate.id === input.selector.id);
    if (!row) return;
    if (input.update.status) {
      row.status = input.update.status;
      row.collection_id = null;
    }
    if (input.update.metadata) row.metadata = { ...row.metadata, ...input.update.metadata };
  });
  (updateProductsWorkflow as unknown as jest.Mock).mockReturnValue({ run });
  const graph = jest.fn(async () => ({ data: rows }));
  const container = {
    resolve: (key: string) => key === ContainerRegistrationKeys.LOGGER ? { info, error } : { graph },
  };
  return { info, error, run, container: container as never };
}

const originalEnv = { ...process.env };

afterEach(() => {
  process.env = { ...originalEnv };
  rows[0].status = "published";
  rows[0].collection_id = "pcol_sale";
  rows[2].metadata = { shop_subcategory: "Sofas" };
});

test("dry-run logs the catalogue changes and writes nothing", async () => {
  delete process.env.SHOP_CATALOGUE_APPLY;
  process.env.DATABASE_URL = "postgres://f0rge:f0rge@127.0.0.1:5432/f0rge";
  const { info, run, container } = harness();
  await adjustShopCatalogue({ container, args: [] });
  expect(run).not.toHaveBeenCalled();
  expect(info).toHaveBeenCalledWith(expect.stringContaining("dry-run"));
  expect(info).toHaveBeenCalledWith(expect.stringContaining("Stone Chair"));
  expect(info).toHaveBeenCalledWith(expect.stringContaining("Swank Chair"));
  expect(info).toHaveBeenCalledWith(expect.stringContaining("Database host: 127.0.0.1"));
  expect(info.mock.calls.map(([line]) => String(line)).join("\n")).not.toContain("Kidman");
});

test("apply on a local database drafts Stone Chair and shelves Swank, then changes nothing", async () => {
  process.env.SHOP_CATALOGUE_APPLY = "1";
  process.env.DATABASE_URL = "postgres://f0rge:f0rge@127.0.0.1:5432/f0rge";
  const { run, container } = harness();
  await adjustShopCatalogue({ container, args: [] });
  expect(run).toHaveBeenCalledTimes(2);
  expect(run).toHaveBeenCalledWith({ input: { selector: { id: "prod_stone" }, update: { status: "draft", collection_id: null } } });
  expect(run).toHaveBeenCalledWith({ input: { selector: { id: "prod_swank" }, update: { metadata: { shop_subcategory: "Armchairs" } } } });

  run.mockClear();
  await adjustShopCatalogue({ container, args: [] });
  expect(run).not.toHaveBeenCalled();
});

test("apply refuses a non-local database unless the host is confirmed", async () => {
  process.env.SHOP_CATALOGUE_APPLY = "1";
  process.env.DATABASE_URL = "postgres://f0rge:secret@db.example.com:5432/f0rge";
  delete process.env.SHOP_CATALOGUE_CONFIRM_HOST;
  const { run, container } = harness();
  await expect(adjustShopCatalogue({ container, args: [] })).rejects.toThrow("was not applied to db.example.com");
  expect(run).not.toHaveBeenCalled();
});
