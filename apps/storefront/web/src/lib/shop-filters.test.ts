import { describe, expect, it } from "vitest";
import type { ListedPiece, ListedVariant } from "./medusa";
import { inSentence, readShopFilters, shelfTypes, shopFacetCount, shopMatches, shopShelves, subcategorySlug, writeShopFilters } from "./shop-filters";

const variant = (id: string, price: number, availability: ListedVariant["availability"]): ListedVariant => ({
  id, name: id, options: {}, price, priceLabel: `R${price}`, was: null, swatch: null, availability, images: [`/${id}.jpg`],
});

const pieces: ListedPiece[] = [{
  id: "table", title: "Dining table", href: "/product/group-table", price: 7499, priceLabel: "From R7499", justArrived: false, optionAxes: [],
  categories: [{ id: "dining", name: "Dining Room", handle: "dining-room" }],
  variants: [variant("gold", 7499, "made-to-order"), variant("silver", 7500, "in-stock")],
}];

describe("shop filters", () => {
  it("matches price and availability on the same purchasable SKU", () => {
    const availability = ["in-stock", "made-to-order"] as const;
    const under = readShopFilters(new URLSearchParams("price=under-7500&availability=in-stock"), true, [...availability]);
    expect(shopMatches(pieces, under)).toEqual([]);
    expect(shopFacetCount(pieces, under, "price", "7500-15000")).toBe(1);
    expect(shopMatches(pieces, { ...under, price: ["7500-15000"] })[0]).toMatchObject({
      href: "/product/group-table?variant=silver", price: 7500, priceLabel: "R7500",
      variant: { images: ["/silver.jpg"] }, variants: pieces[0].variants,
    });
  });

  it("finds priced sold-out options and keeps price and availability on the same variant", () => {
    const group = [{ ...pieces[0], variants: [variant("sold-out", 7499, null), variant("available", 8500, "in-stock")] }];
    const priceOnly = readShopFilters(new URLSearchParams("price=under-7500"), true, ["in-stock"]);
    expect(shopMatches(group, priceOnly)[0]?.href).toBe("/product/group-table?variant=sold-out");
    expect(shopFacetCount(group, priceOnly, "price", "under-7500")).toBe(1);
    expect(shopMatches(group, { ...priceOnly, availability: ["in-stock"] })).toEqual([]);
    expect(shopMatches(group, { ...priceOnly, price: ["under-7500", "7500-15000"] })[0]?.variant?.id).toBe("available");
  });

  it("applies category-page price bands to individual SKUs without accepting other categories", () => {
    const raw = new URLSearchParams("categories=bedroom&price=7500-15000&price=invalid&price=7500-15000&utm_source=example");
    const filters = readShopFilters(raw, false, []);
    expect(filters.price).toEqual(["7500-15000"]);
    expect(filters.categories).toEqual([]);
    expect(shopMatches(pieces, filters)[0]?.variant?.id).toBe("silver");
    expect(writeShopFilters(raw, filters)).toBe("utm_source=example&price=7500-15000");
  });

  it("ignores invalid and unavailable URL choices and retains unrelated parameters", () => {
    const raw = new URLSearchParams("categories=dining-room&categories=not-a-category&price=under-7500&availability=made-to-order&sort=constructor&utm_source=example");
    const filters = readShopFilters(raw, true, []);
    expect(filters).toEqual({ categories: ["dining-room"], price: ["under-7500"], availability: [], type: null, sort: "name" });
    expect(writeShopFilters(raw, filters)).toBe("utm_source=example&categories=dining-room&price=under-7500");
  });

  describe("sub-category shelves", () => {
    const dining = (id: string, price: number, subcategory?: string): ListedPiece => ({
      ...pieces[0], id, title: id, price, subcategory, variants: [variant(`${id}-v`, price, "in-stock")],
    });
    const room = [
      dining("Alba", 4590, "Dining chairs"), dining("Cassia", 19990, "Dining tables"), dining("Amahle", 2490, " Dining chairs "),
      dining("Chela", 24990, "Dining tables"), dining("Kora", 3990, "Dining chairs"), dining("Ottoman", 5000, "Benches"), dining("Loose", 3000),
    ];
    const types = shelfTypes(room);
    const slugs = types.map(({ slug }) => slug);

    it("slugs names for the URL and lowercases them inside a sentence", () => {
      expect(subcategorySlug("Dining chairs")).toBe("dining-chairs");
      expect(subcategorySlug("  Café & bar stools! ")).toBe("cafe-bar-stools");
      expect(subcategorySlug()).toBe("");
      expect(types.map(({ slug, name }) => types.find((type) => type.slug === subcategorySlug(name))?.slug === slug)).toEqual([true, true, true]);
      expect(inSentence("Dining Room")).toBe("dining room");
      expect(inSentence("TV units")).toBe("TV units");
    });

    it("needs two distinct sub-categories before a category gets shelves", () => {
      expect(slugs).toEqual(["dining-chairs", "dining-tables", "benches"]);
      expect(shelfTypes([room[0], room[2], room[6]])).toEqual([]);
      expect(shelfTypes([room[0], room[1]])).toHaveLength(2);
    });

    it("orders shelves by size then name, keeps the sort inside each and puts unassigned pieces last", () => {
      const filters = readShopFilters(new URLSearchParams("sort=price-desc"), false, ["in-stock"], slugs);
      const shelves = shopShelves(shopMatches(room, filters), types);
      expect(shelves.map(({ name, pieces: shelf }) => [name, shelf.map(({ id }) => id)])).toEqual([
        ["Dining chairs", ["Alba", "Kora", "Amahle"]],
        ["Dining tables", ["Chela", "Cassia"]],
        ["Benches", ["Ottoman"]],
        ["More pieces", ["Loose"]],
      ]);
      expect(shopShelves([room[5], room[0]], types).map(({ name }) => name)).toEqual(["Benches", "Dining chairs"]);
    });

    it("combines a type with price filters and facet counts, and drops empty shelves", () => {
      const params = new URLSearchParams("type=dining-tables&price=under-7500");
      const filters = readShopFilters(params, false, ["in-stock"], slugs);
      expect(filters.type).toBe("dining-tables");
      expect(shopMatches(room, filters)).toEqual([]);
      expect(shopFacetCount(room, filters, "price", "15000-30000")).toBe(2);
      expect(shopFacetCount(room, { ...filters, type: null }, "price", "under-7500")).toBe(5);
      expect(shopShelves(shopMatches(room, { ...filters, type: null }), types).map(({ name, pieces: shelf }) => `${name} ${shelf.length}`))
        .toEqual(["Dining chairs 3", "Benches 1", "More pieces 1"]);
      expect(writeShopFilters(params, { ...filters, price: [] })).toBe("type=dining-tables");
      expect(writeShopFilters(params, { ...filters, type: null })).toBe("price=under-7500");
    });

    it("puts names that slugify to nothing in More pieces", () => {
      const odd = [...room, dining("Ampersand", 3000, "&"), dining("Tokyo", 3000, "椅子")];
      const oddTypes = shelfTypes(odd);
      expect(oddTypes.map(({ slug }) => slug)).toEqual(slugs);
      expect(shopShelves(shopMatches(odd, readShopFilters(new URLSearchParams(), false, [], [])), oddTypes).at(-1))
        .toMatchObject({ slug: "", name: "More pieces", pieces: [{ id: "Ampersand" }, { id: "Loose" }, { id: "Tokyo" }] });
    });

    it("ignores an unknown type, and any type on Shop all", () => {
      expect(readShopFilters(new URLSearchParams("type=sideboards"), false, [], slugs).type).toBeNull();
      expect(readShopFilters(new URLSearchParams("type=dining-chairs"), true, [], slugs).type).toBeNull();
      expect(readShopFilters(new URLSearchParams("type=dining-chairs"), false, [], []).type).toBeNull();
    });
  });
});
