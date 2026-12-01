import { assert, describe, expect, it, vi } from "vitest";
import { cardOptionGroups } from "./card-options";
import { productPageCopy, productStructuredData } from "./product-seo";
import { pickVariant, productVariantOptions } from "./product-variants";

vi.mock("server-only", () => ({}));
vi.stubEnv("NEXT_PUBLIC_MEDUSA_PUBLISHABLE_KEY", "pk_test_fixture");
const { getStoreProduct, listedPiece, listShopProducts, listStoreProducts, saleOriginal, swatchHex, variantQuantityCaps } = await import("./medusa");
vi.unstubAllEnvs();
import type { MedusaVariant, StoreProduct } from "./medusa";

const price = (calculated: number, original: number | null, type: string | null, currency = "zar"): MedusaVariant["calculated_price"] => ({
  calculated_amount: calculated, original_amount: original, currency_code: currency, calculated_price: { price_list_type: type },
});
const variant = (overrides: Partial<MedusaVariant> = {}): MedusaVariant => ({
  id: "variant_simone_grey", sku: "SIMONE-GREY", title: "Grey velvet", inventory_quantity: 1, options: [], images: [],
  calculated_price: price(29_600, 29_600, null), ...overrides,
});

describe("shop catalogue snapshot", () => {
  it("shares a load, expires, retries after an error and leaves other catalogue reads fresh", async () => {
    const clock = vi.spyOn(Date, "now").mockReturnValue(0);
    let title = "Simone King Bed";
    let available = true;
    const fetchStore = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      if (new URL(String(input)).pathname === "/store/regions") {
        return Response.json({ regions: [{ id: "reg_fixture", currency_code: "zar" }] });
      }
      if (!available) return new Response(null, { status: 503 });
      const product: StoreProduct = {
        id: "prod_simone", handle: "firstout-group-51632a5c-8dfc-55d5-9d12-b1e05f4ac5ee", title, description: null, variants: [variant()],
      };
      return Response.json({ products: [product], count: 1 });
    });

    try {
      const first = listShopProducts();
      expect(listShopProducts()).toBe(first);
      expect(await first).toMatchObject([{ title: "Simone King Bed" }]);
      expect(fetchStore).toHaveBeenCalledTimes(2);

      clock.mockReturnValue(14_999);
      title = "Updated Simone King Bed";
      expect(await listShopProducts()).toMatchObject([{ title: "Simone King Bed" }]);
      expect(fetchStore).toHaveBeenCalledTimes(2);
      expect(await listStoreProducts()).toMatchObject([{ title }]);

      clock.mockReturnValue(15_000);
      available = false;
      await expect(listShopProducts()).rejects.toThrow("Medusa Store API returned 503");
      available = true;
      expect(await listShopProducts()).toMatchObject([{ title }]);
      expect(fetchStore).toHaveBeenCalledTimes(8);
    } finally {
      clock.mockRestore();
      fetchStore.mockRestore();
    }
  });
});

describe("sell rules", () => {
  it("reach the page and the bag caps only as positive integers", async () => {
    const pairs = variant({ id: "variant_pairs", inventory_quantity: 5, metadata: { sell_multiple: 2, min_quantity: 4 } });
    const odd = variant({ id: "variant_odd", metadata: { sell_multiple: "2", min_quantity: 0 } as unknown as MedusaVariant["metadata"] });
    const fetchStore = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      if (new URL(String(input)).pathname === "/store/regions") return Response.json({ regions: [{ id: "reg_fixture", currency_code: "zar" }] });
      return Response.json({ products: [{ id: "prod_pairs", handle: "firstout-11111111-1111-4111-8111-111111111111", title: "Pairs", description: null, variants: [pairs, odd] }], count: 1 });
    });
    try {
      const [product] = await listStoreProducts();
      expect(product.variants.map(({ metadata }) => [metadata?.sell_multiple, metadata?.min_quantity])).toEqual([[2, 4], [1, 1]]);
      expect(Object.fromEntries(await variantQuantityCaps(["prod_pairs"]))).toEqual({
        variant_pairs: { cap: 5, multiple: 2, minimum: 4 },
        variant_odd: { cap: 1, multiple: 1, minimum: 1 },
      });
    } finally {
      fetchStore.mockRestore();
    }
  });
});

describe("public product attributes", () => {
  it("only exposes each selected SKU's named colour, component labels and positive measurements", async () => {
    const handle = "firstout-group-11111111-1111-4111-8111-111111111111";
    const fixture = { ...variant(), metadata: { colour_name: "  Bronze  ", component_dimensions_cm: [
      { label: "  Taller table ", height: 42, diameter: 50, width: -1, depth: "unverified", trade_note: "staff only" },
      { label: "No valid dimensions", height: 0 }, null, { height: 70 },
    ] } };
    const fetchStore = vi.spyOn(globalThis, "fetch").mockImplementation(async input =>
      new URL(String(input)).pathname === "/store/regions"
        ? Response.json({ regions: [{ id: "reg_fixture", currency_code: "zar" }] })
        : Response.json({ products: [{ id: "prod_set", handle, title: "Tables", description: null,
          variants: [fixture, variant({ id: "other" })] }], count: 1 }));
    try {
      const product = await getStoreProduct(handle);
      expect(product?.variants[0].metadata?.colour_name).toBe("Bronze");
      expect(product?.variants[0].metadata?.component_dimensions_cm).toEqual([{ label: "Taller table", height: 42, diameter: 50 }]);
      expect(product?.variants[1].metadata?.colour_name).toBeUndefined();
      expect(product?.variants[1].metadata?.component_dimensions_cm).toEqual([]);
    } finally { fetchStore.mockRestore(); }
  });
});

describe("shop sub-category", () => {
  const stone = "firstout-d6343a1f-80eb-491e-9443-d361905c097c";
  const thera = "firstout-79fd64a4-fe55-42b6-985b-f34950f31c6a";
  const swank = "firstout-group-1264ca15-15cc-50e6-8bda-9cf667b1f203";
  const winslet = "firstout-group-f540c58b-6105-5398-958c-a2ecb436ca84";
  const namesake = "firstout-11111111-1111-4111-8111-111111111111";
  const seating = "sofas-armchairs";
  const dining = "dining-room";

  it.each([
    { handle: stone, title: "Stone Chair", categories: [seating], shelf: "Armchairs", expectedCategories: [], expectedShelf: undefined },
    { handle: stone, title: "Renamed chair", categories: [seating, "bedroom"], shelf: "Bedroom chairs", expectedCategories: ["bedroom"], expectedShelf: "Bedroom chairs" },
    { handle: thera, title: "Thera Dining Chair", categories: [dining], shelf: "Dining chairs", expectedCategories: [dining], expectedShelf: undefined },
    { handle: swank, title: "Swank Chair", categories: [seating], shelf: "Sofas", expectedCategories: [seating], expectedShelf: "Armchairs" },
    { handle: winslet, title: "Winslet Swivel Chair", categories: [seating], shelf: "Sofas", expectedCategories: [seating], expectedShelf: "Armchairs" },
    { handle: namesake, title: "Stone Chair", categories: [seating], shelf: "Armchairs", expectedCategories: [seating], expectedShelf: "Armchairs" },
    { handle: thera, title: "Thera Dining Chair", categories: [dining], shelf: "Benches", expectedCategories: [dining], expectedShelf: "Benches" },
    { handle: swank, title: "Swank Chair", categories: ["bedroom"], shelf: "Sofas", expectedCategories: ["bedroom"], expectedShelf: "Sofas" },
    { handle: winslet, title: "Winslet Swivel Chair", categories: [seating], shelf: "Accent chairs", expectedCategories: [seating], expectedShelf: "Accent chairs" },
  ])("keeps $title available and corrects only its reviewed placement ($categories / $shelf)", async ({
    handle, title, categories, shelf, expectedCategories, expectedShelf,
  }) => {
    const source: StoreProduct = {
      id: "prod_fixture", handle, title, description: null, status: "published", variants: [variant()],
      categories: categories.map((name) => ({ id: name, handle: name, name })), metadata: { shop_subcategory: shelf },
    };
    const fetchStore = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) => {
      const { pathname, searchParams } = new URL(String(input));
      if (pathname === "/store/regions") return Response.json({ regions: [{ id: "reg_fixture", currency_code: "zar" }] });
      const products = !searchParams.has("handle") || searchParams.get("handle") === handle ? [source] : [];
      return Response.json({ products, count: products.length });
    });
    try {
      const products = await listStoreProducts();
      expect(products).toHaveLength(1);
      const piece = listedPiece(products[0]);
      expect(piece.categories?.map((category) => category.handle)).toEqual(expectedCategories);
      expect(piece.subcategory).toBe(expectedShelf);
      expect(piece.variants[0].availability).toBe("in-stock");
      expect(await getStoreProduct(piece.href.slice("/product/".length))).toEqual(products[0]);
    } finally { fetchStore.mockRestore(); }
  });

  it("survives the public projection into the listed piece as trimmed text, and null or junk means none", async () => {
    const handle = (n: number) => `firstout-${String(n).repeat(8)}-1111-4111-8111-111111111111`;
    const values: unknown[] = ["  Dining chairs ", null, "   ", 42, "x".repeat(65), "TV units"];
    const fetchStore = vi.spyOn(globalThis, "fetch").mockImplementation(async input =>
      new URL(String(input)).pathname === "/store/regions"
        ? Response.json({ regions: [{ id: "reg_fixture", currency_code: "zar" }] })
        : Response.json({ products: values.map((value, index) => ({ id: `prod_${index}`, handle: handle(index + 1), title: "Chair", description: null,
          metadata: { shop_subcategory: value, internal_note: "staff only" }, variants: [variant()] })), count: values.length }));
    try {
      const products = await listStoreProducts();
      expect(products[0].metadata).not.toHaveProperty("internal_note");
      expect(products.map((product) => listedPiece(product).subcategory)).toEqual(["Dining chairs", undefined, undefined, undefined, undefined, "TV units"]);
    } finally { fetchStore.mockRestore(); }
  });
});

describe("public material names", () => {
  it("projects reviewed labels to the product, listing and search metadata using the original option and variant IDs", async () => {
    const handle = "firstout-group-11111111-1111-4111-8111-111111111111";
    const axis = { id: "opt_upholstery", title: "Upholstery material" };
    const sand = { id: "opt_sand", value: "Solo 111" };
    const taupe = { id: "opt_taupe", value: "Solo 451" };
    const source: StoreProduct = {
      id: "prod_kidman", handle, title: "Kidman Corner Sofa", description: null,
      options: [{ ...axis, values: [sand, taupe] }],
      variants: [
        variant({ id: "variant_taupe", sku: "P20302PC3", title: taupe.value, options: [{ ...taupe, option: axis }] }),
        variant({ id: "variant_sand", sku: "P20307PC3", title: sand.value, options: [{ ...sand, option: axis }] }),
        variant({ id: "variant_same_finish", sku: "LARGER-SAND", title: sand.value, options: [{ ...sand, option: axis }] }),
        variant({ id: "variant_same_name", sku: "NEW-SAND", title: "Sand Fabric", options: [{ id: "opt_new_sand", value: "Sand Fabric", option: axis }] }),
        variant({ id: "variant_new", sku: "NEW", title: "New upholstery", options: [{ id: "opt_new", value: "New upholstery", option: axis }] }),
      ],
    };
    const fetchStore = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) =>
      new URL(String(input)).pathname === "/store/regions"
        ? Response.json({ regions: [{ id: "reg_fixture", currency_code: "zar" }] })
        : Response.json({ products: [source], count: 1 }));
    try {
      const page = await getStoreProduct(handle);
      assert.isNotNull(page);
      expect(page.options?.[0].values).toEqual([
        { id: sand.id, value: "Sand Fabric", sourceValue: sand.value }, { id: taupe.id, value: "Taupe Fabric", sourceValue: taupe.value },
      ]);
      expect(listedPiece(page).variants.map(({ id, name, options }) => ({ id, name, options }))).toEqual([
        { id: "variant_taupe", name: "Taupe Fabric", options: { opt_upholstery: "Taupe Fabric" } },
        { id: "variant_sand", name: "Sand Fabric", options: { opt_upholstery: "Sand Fabric" } },
        { id: "variant_same_finish", name: "Sand Fabric", options: { opt_upholstery: "Sand Fabric" } },
        { id: "variant_same_name", name: "Sand Fabric", options: { opt_upholstery: "Sand Fabric" } },
        { id: "variant_new", name: "New upholstery", options: { opt_upholstery: "New upholstery" } },
      ]);
      const piece = listedPiece(page);
      const [cardAxis] = cardOptionGroups(piece, piece.variants[2]);
      expect(cardAxis.choices.map(({ label }) => label)).toEqual(["Sand Fabric", "Taupe Fabric", "New upholstery"]);
      expect(cardAxis.choices[0]).toMatchObject({ label: "Sand Fabric", swatchImage: "/swatches/p20305-thumb.webp", variantId: "variant_same_finish", selected: true });
      expect(cardAxis.choices[1]).toMatchObject({ label: "Taupe Fabric", swatchImage: "/swatches/p20306-thumb.webp", variantId: "variant_taupe" });
      expect(productVariantOptions(page, "source")[0].availableValues).toEqual(["Solo 111", "Solo 451", "Sand Fabric", "New upholstery"]);
      expect(pickVariant(page.variants, page.variants[0], axis.id, "Sand Fabric")?.id).toBe("variant_same_name");
      expect(productPageCopy(page, page.variants[0]).title).toContain("Taupe Fabric");
      expect(productPageCopy(page).description).toContain("Sand Fabric");
      const data = productStructuredData(page, `/product/${handle}`, {
        NEXT_PUBLIC_BASE_URL: "https://www.daskasas.co.za", RAILWAY_ENVIRONMENT_NAME: "production",
        STOREFRONT_PRIVATE_PREVIEW: "off", STOREFRONT_INDEXING_ENABLED: "true",
      });
      expect(data).toContain('"material":"Taupe Fabric"');
      expect(data).not.toContain("Solo 451");
    } finally {
      fetchStore.mockRestore();
    }
  });

  it("expands the Casablanca legacy title only for the reviewed SKU and original spelling", async () => {
    const oldTitle = "Casablanca Dining Chair Grey PU & S/Steel";
    const fixture: StoreProduct = {
      id: "prod_casablanca", handle: "firstout-11111111-1111-4111-8111-111111111111", title: oldTitle,
      description: null, variants: [variant({ sku: "P61625" })],
    };
    const fetchStore = vi.spyOn(globalThis, "fetch").mockImplementation(async (input) =>
      new URL(String(input)).pathname === "/store/regions"
        ? Response.json({ regions: [{ id: "reg_fixture", currency_code: "zar" }] })
        : Response.json({ products: [fixture], count: 1 }));
    try {
      expect(await listStoreProducts()).toMatchObject([{ title: "Casablanca Dining Chair – Grey Faux Leather & Stainless Steel" }]);
      fixture.title = "Casablanca Dining Chair with a Silver Frame";
      expect(await listStoreProducts()).toMatchObject([{ title: fixture.title }]);
      fixture.title = oldTitle;
      fixture.variants[0].sku = "NEW";
      expect(await listStoreProducts()).toMatchObject([{ title: oldTitle }]);
    } finally {
      fetchStore.mockRestore();
    }
  });
});

describe("sale price", () => {
  it("comes only from a sale price list that lowers a ZAR price", () => {
    expect(saleOriginal(variant({ calculated_price: price(29_600, 34_990, "sale") }))).toBe(34_990);
    expect(saleOriginal(variant({ calculated_price: price(29_600, 34_990, "override") }))).toBeNull();
    expect(saleOriginal(variant({ calculated_price: price(29_600, 29_600, "sale") }))).toBeNull();
    expect(saleOriginal(variant({ calculated_price: price(29_600, 34_990, "sale", "usd") }))).toBeNull();
    expect(saleOriginal(variant({ calculated_price: undefined }))).toBeNull();
  });
});

describe("swatch colour", () => {
  it("accepts only lowercase #rrggbb", () => {
    expect(swatchHex("#9b9592")).toBe("#9b9592");
    for (const value of ["#9B9592", "#999", "red", "#9b9592;background:url(x)", null, 42]) expect(swatchHex(value)).toBeNull();
  });
});

describe("listed piece", () => {
  it("projects name, sale, swatch and the just-arrived tag", () => {
    const product: StoreProduct = {
      id: "prod_simone", handle: "firstout-group-51632a5c-8dfc-55d5-9d12-b1e05f4ac5ee", title: "Simone King Bed", description: null,
      tags: [{ value: "bedroom" }, { value: "just-arrived" }],
      variants: [
        variant({ metadata: { swatch_hex: "#9b9592" }, calculated_price: price(25_000, 29_600, "sale"), options: [{ id: "opt_val_grey", option_id: "colour", value: "Grey velvet" }] }),
        variant({ id: "variant_simone_gold", title: "Gold velvet", metadata: { swatch_hex: "#B8902E" } }),
      ],
    };
    const piece = listedPiece(product);
    expect(piece.justArrived).toBe(true);
    expect(piece.variants.map(({ name, options, was, swatch }) => ({ name, options, was, swatch }))).toEqual([
      { name: "Grey velvet", options: { colour: "Grey velvet" }, was: 29_600, swatch: "#9b9592" },
      { name: "Gold velvet", options: {}, was: null, swatch: null },
    ]);
    expect(listedPiece({ ...product, tags: undefined }).justArrived).toBe(false);
  });
  it("uses real size and colour values and keeps compatible selections when switching axes", () => {
    const sized = (id: string, colour: string, size: string, amount: number, stock: number) => variant({
      id, options: [{ id: colour, value: colour, option_id: "colour" }, { id: size, value: size, option_id: "size" }],
      metadata: { swatch_hex: colour === "Gold" ? "#ccaa00" : "#999999" },
      inventory_quantity: stock, calculated_price: price(amount, amount, null),
    });
    const product: StoreProduct = {
      id: "table", handle: "table", title: "Table", description: null,
      options: [{ id: "size", title: "Size" }, { id: "colour", title: "Colour",
        values: ["Bronze", "Silver", "Gold"].map((value) => ({ id: value, value })) }],
      variants: [
        sized("gold-small", "Gold", "160 cm", 100, 1), sized("silver-small", "Silver", "160 cm", 200, 1),
        sized("silver-large", "Silver", "200 cm", 250, 1), sized("silver-large-unavailable", "Silver", "200 cm", 50, 0),
      ],
    };
    const piece = listedPiece(product);
    const [sizes, colours] = cardOptionGroups(piece, piece.variants[0]);
    expect(sizes.kind).toBe("size");
    expect(sizes.choices.map(({ label, variantId, swatch }) => [label, variantId, swatch])).toEqual([
      ["160 cm", "gold-small", undefined], ["200 cm", "silver-large", undefined],
    ]);
    expect(colours.kind).toBe("colour");
    expect(colours.choices.map(({ label, variantId, swatch }) => [label, variantId, swatch])).toEqual([
      ["Silver", "silver-small", "#999999"], ["Gold", "gold-small", "#ccaa00"],
    ]);
    expect(cardOptionGroups(piece, piece.variants[3])[0].choices[1]).toMatchObject({ selected: true, variantId: "silver-large-unavailable" });
    expect(listedPiece({ ...product, variants: [product.variants[0]] }).optionAxes).toEqual([]);
  });

  it("keeps named swatches selectable on legacy variants without axes and avoids inferring finishes from sizes", () => {
    const gold = variant({ id: "gold", title: "Gold", metadata: { swatch_hex: "#eecc00" } });
    const silver = variant({ id: "silver", title: "Silver", metadata: { swatch_hex: "#888888" } });
    const product: StoreProduct = { id: "old", title: "Old table", handle: "old", description: null, variants: [gold, silver] };
    const legacy = listedPiece(product);
    expect(cardOptionGroups(legacy, legacy.variants[0])).toMatchObject([{ kind: "finish", choices: [
      { label: "Gold", swatch: "#eecc00", variantId: "gold", selected: true },
      { label: "Silver", swatch: "#888888", variantId: "silver", selected: false },
    ] }]);
    const sizeOnly = listedPiece({ ...product, options: [{ id: "size", title: "Size" }],
      variants: [gold, silver].map((sku, index) => ({ ...sku, options: [{ id: sku.id, option_id: "size", value: index ? "Small" : "Large" }] })) });
    expect(sizeOnly.optionAxes.map(({ kind }) => kind)).toEqual(["size"]);
  });

  it("uses the approved fabric kind and swatches when a generic upholstery axis has photographic samples", () => {
    const samples = [
      ["P20305", "Sand Fabric"], ["P20306", "Taupe Fabric"],
    ];
    const piece = listedPiece({
      id: "swank", handle: "swank", title: "Swank Chair", description: null,
      options: [{ id: "upholstery", title: "Upholstery" }],
      variants: samples.map(([sku, value]) => variant({ id: sku, sku, options: [{ id: value, option_id: "upholstery", value }] })),
    });
    expect(cardOptionGroups(piece, piece.variants[0])).toMatchObject([{ kind: "fabric", choices: [
      { selected: true, label: "Sand Fabric", swatchImage: "/swatches/p20305-thumb.webp" },
      { selected: false, label: "Taupe Fabric", swatchImage: "/swatches/p20306-thumb.webp" },
    ] }]);
  });

  it("offers three Alexa materials linked to their original variants", () => {
    const rows = [
      ["P62131X2", "Grey / silver frame"], ["P62132X2", "White Faux Leather"], ["P62129X2", "Navy Velvet"],
    ];
    const piece = listedPiece({
      id: "alexa", handle: "alexa", title: "Alexa Dining Chair", description: null,
      options: [{ id: "upholstery", title: "Upholstery" }],
      variants: rows.map(([sku, value]) => variant({ id: sku, sku, options: [{ id: value, option_id: "upholstery", value }] })),
    });
    expect(cardOptionGroups(piece, piece.variants[0])).toMatchObject([{ kind: "material", choices: [
      { label: "Light Grey Fabric", variantId: "P62131X2", swatchImage: "/swatches/p62131x2-thumb.webp", selected: true },
      { label: "White Faux Leather", variantId: "P62132X2", swatchImage: "/swatches/p62132x2-thumb.webp", selected: false },
      { label: "Navy Velvet", variantId: "P62129X2", swatchImage: "/swatches/p62129x2-thumb.webp", selected: false },
    ] }]);
  });

  it("does not list stock that cannot make up the minimum order as available", () => {
    const product: StoreProduct = {
      id: "prod_pairs", handle: "firstout-11111111-1111-4111-8111-111111111111", title: "Pairs", description: null,
      variants: [
        variant({ id: "variant_last_odd", inventory_quantity: 1, metadata: { sell_multiple: 2, min_quantity: 2 } }),
        variant({ id: "variant_pair_left", inventory_quantity: 2, metadata: { sell_multiple: 2, min_quantity: 2 } }),
      ],
    };
    expect(listedPiece(product).variants.map(({ availability }) => availability)).toEqual([null, "in-stock"]);
  });
});
