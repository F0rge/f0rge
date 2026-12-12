import { describe, expect, it, vi } from "vitest";
import type { StoreProduct } from "@/lib/medusa";
import { productRoom } from "./room-data";

vi.mock("server-only", () => ({}));

const chair: StoreProduct = {
  id: "chair",
  handle: "firstout-group-chair",
  title: "Biles",
  description: null,
  variants: [
    { id: "textured", sku: "P62674" },
    {
      id: "faux",
      sku: "P62673",
      metadata: { dimensions_cm: { width: 88, depth: 88, height: 82, diameter: null } },
      calculated_price: { calculated_amount: 5432, currency_code: "zar" },
      images: [{ id: "a", url: "/faux.jpg" }],
    },
    { id: "other", sku: "OTHER" },
  ],
};

describe("shop the Delphine room", () => {
  it("only offers known SKUs, even on a grouped product", () => {
    const room = productRoom(chair, Promise.resolve([]))!;
    expect(room.entries.textured.notice).toContain("grey faux leather");
    expect(room.entries.faux.notice).toBeUndefined();
    expect(room.entries.other).toBeUndefined();
    expect(
      productRoom({ ...chair, variants: [{ id: "other", sku: null }] }, Promise.resolve([])),
    ).toBeUndefined();
  });

  it("links to the pictured finish and uses only that variant's public catalogue fields", async () => {
    const sofa = {
      ...chair,
      id: "sofa",
      handle: "firstout-sofa",
      variants: [{ id: "leather", sku: "P20254PC6" }],
    };
    const listings = await productRoom(sofa, Promise.resolve([chair]))!.listings;
    expect(listings.biles).toMatchObject({
      href: "/product/firstout-group-chair?variant=faux",
      photos: ["/faux.jpg"],
      measurements: ["88 cm", "88 cm", "82 cm"],
    });
    expect(listings.biles?.price.replace(/\s/g, "")).toContain("5432");
    expect(listings.delphine?.price).toBe("Price unavailable");
    expect(listings.kinita).toBeUndefined();
  });

  it("does not attribute the alternate finish's price or photos to a missing model", async () => {
    const room = productRoom({ ...chair, variants: [chair.variants[0]] }, Promise.resolve([]))!;
    expect(await room.listings).toEqual({});
  });
});
