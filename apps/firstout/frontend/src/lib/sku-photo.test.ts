import { describe, expect, it } from "vitest";
import { skuPhotoUrl } from "./api";

describe("staff SKU photo URLs", () => {
  it("keys photos by version, slot and display size", () => {
    const sku = { id: "chair", photo_version: "v1" };
    expect(skuPhotoUrl(sku, "thumb")).toBe("/api/v1/skus/chair/photo?size=thumb&v=v1");
    expect(skuPhotoUrl({ ...sku, photo_version: "v2" }, "card", 2))
      .toBe("/api/v1/skus/chair/photo?size=card&slot=2&v=v2");
  });

  it("can draw photos from older SKU lists and options without a version", () => {
    for (const fields of [{ photo_storage_key: "old.jpg" }, { gallery_photo_count: 2 }, { has_photo: true }]) {
      expect(skuPhotoUrl({ id: "chair", ...fields }, "thumb")).toBe("/api/v1/skus/chair/photo?size=thumb");
    }
  });

  it("skips a missing photo, including a removed photo with an explicit null version", () => {
    expect(skuPhotoUrl({ id: "chair", has_photo: false }, "thumb")).toBeUndefined();
    expect(skuPhotoUrl({ id: "chair", photo_version: null, has_photo: true }, "card")).toBeUndefined();
  });
});
