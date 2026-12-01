import type { MedusaContainer } from "@medusajs/framework/types";
import { Modules } from "@medusajs/framework/utils";
import { updateProductsWorkflow } from "@medusajs/medusa/core-flows";
import { catalogueProductUpdate } from "./catalogue-adjustments";
import { applyCatalogueAdjustments } from "./scripts/bootstrap-storefront";

jest.mock("@medusajs/medusa/core-flows", () => ({ updateProductsWorkflow: jest.fn() }));

test("release reconciles only the four Firstout identities and performs no writes on replay", async () => {
  const product = (id: string, title: string, external_id: string) => ({
    id, title, external_id, handle: id, status: "published", collection_id: "sale" as string | null,
    metadata: { shop_subcategory: "Sofas", staff_note: "keep" },
  });
  const stone = product("s", "Renamed chair", "firstout-d6343a1f-80eb-491e-9443-d361905c097c");
  const thera = product("t", "Thera Dining Chair", "firstout-79fd64a4-fe55-42b6-985b-f34950f31c6a");
  const swank = product("a", "Swank Chair", "firstout-group-1264ca15-15cc-50e6-8bda-9cf667b1f203");
  const winslet = product("w", "Winslet Swivel Chair", "firstout-group-f540c58b-6105-5398-958c-a2ecb436ca84");
  const namesake = { ...product("n", "Stone Chair", "firstout-other"), handle: stone.external_id };
  const rows = [stone, thera, swank, winslet, namesake];
  const graph = jest.fn(async ({ filters }: { filters: { external_id: string[] } }) => ({
    data: rows.filter((row) => filters.external_id.includes(row.external_id)),
  }));
  type Update = NonNullable<ReturnType<typeof catalogueProductUpdate>>;
  const run = jest.fn(async ({ input }: { input: { selector: { id: string }; update: Update } }) => {
    const row = rows.find((item) => item.id === input.selector.id)!;
    if (input.update.metadata) Object.assign(row.metadata, input.update.metadata);
    else Object.assign(row, input.update);
  });
  (updateProductsWorkflow as unknown as jest.Mock).mockReturnValue({ run });
  const execute = async (_key: string, work: () => Promise<void>) => work();
  const container = { resolve: (key: string) => key === Modules.LOCKING ? { execute } : { graph } } as unknown as MedusaContainer;

  await applyCatalogueAdjustments(container);
  expect(run.mock.calls.map(([{ input }]) => input)).toEqual([
    { selector: { id: stone.id }, update: { status: "draft", collection_id: null } },
    { selector: { id: thera.id }, update: { status: "draft", collection_id: null } },
    { selector: { id: swank.id }, update: { metadata: { shop_subcategory: "Armchairs" } } },
    { selector: { id: winslet.id }, update: { metadata: { shop_subcategory: "Armchairs" } } },
  ]);
  expect(catalogueProductUpdate(namesake)).toBeNull();
  expect(rows.every((row) => row.metadata.staff_note === "keep")).toBe(true);
  await applyCatalogueAdjustments(container);
  expect(run).toHaveBeenCalledTimes(4);
});
