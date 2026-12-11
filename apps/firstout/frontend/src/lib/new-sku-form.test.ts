import { afterEach, describe, expect, it, vi } from "vitest";

import {
  missingNewSkuFields,
  missingNewSkuMessage,
  newSkuRuleErrors,
  pickSkuPhoto,
  saveNewSku,
  type NewSkuFieldInput,
} from "./new-sku-form";

afterEach(() => vi.unstubAllGlobals());

const ready: NewSkuFieldInput = {
  ourRef: "DC-23-11G",
  name: "Moseli Dining Chair 58*54*79 cm",
  design: "Dining Chair",
  cartonCount: 1,
  recordStockNow: false,
  openingLocationId: "",
  openingQty: 1,
  openingUnitCost: "",
};

describe("missingNewSkuFields", () => {
  it("lets a SKU save with the barcode left blank", () => {
    expect(missingNewSkuFields(ready)).toEqual([]);
    expect(missingNewSkuMessage([])).toBeNull();
  });

  it("names every required field that is still empty", () => {
    const missing = missingNewSkuFields({
      ...ready,
      ourRef: "  ",
      name: "",
      cartonCount: "",
    });
    expect(missing).toEqual(["Our ref", "Name", "Cartons"]);
    expect(missingNewSkuMessage(missing)).toBe(
      "Our ref, Name, and Cartons are required before you can save.",
    );
  });

  it("names a single missing field", () => {
    expect(missingNewSkuMessage(missingNewSkuFields({ ...ready, design: "" }))).toBe(
      "Design is required before you can save.",
    );
  });

  it("names opening-stock fields only when stock is being recorded", () => {
    expect(
      missingNewSkuFields({
        ...ready,
        recordStockNow: true,
        openingLocationId: "",
        openingQty: "",
        openingUnitCost: "0",
      }),
    ).toEqual(["Location", "Quantity on hand", "Unit cost"]);
  });
});

describe("newSkuRuleErrors", () => {
  const rules = { sellMultiple: "2", minSellQty: "4", reorderMin: "", orderUpTo: "" };
  it("accepts a minimum that is a multiple, and blank reorder values", () => {
    expect(newSkuRuleErrors(rules)).toEqual({});
  });
  it("refuses an off-multiple minimum and order up to below the reorder minimum", () => {
    expect(newSkuRuleErrors({ ...rules, minSellQty: "3", reorderMin: "10", orderUpTo: "5" })).toEqual({
      min_sell_qty: "Must be a multiple of 2.",
      order_up_to: "Must be at least the reorder minimum (10).",
    });
    expect(newSkuRuleErrors({ ...rules, sellMultiple: "0" }).sell_multiple).toBeTruthy();
  });
});

describe("pickSkuPhoto", () => {
  it("keeps a PNG whose name has spaces when Carbon returns no added files", () => {
    const file = new File([Uint8Array.from([137, 80, 78, 71])], "1602DC-23-11G dining chair.png", {
      type: "image/png",
    });
    const picked = pickSkuPhoto({ target: { files: [file] } }, []);
    expect(picked.error).toBeNull();
    expect(picked.file).toBe(file);
  });

  it("keeps that PNG when Carbon flags image/* as an invalid type", () => {
    const file = new File([Uint8Array.from([137, 80, 78, 71])], "1602DC-23-11G dining chair.png", {
      type: "image/png",
    });
    Object.assign(file, { invalidFileType: true });
    const picked = pickSkuPhoto(null, [file]);
    expect(picked.error).toBeNull();
    expect(picked.file?.name).toBe("1602DC-23-11G dining chair.png");
  });

  it("reads a dropped file from the drag event", () => {
    const file = new File([Uint8Array.from([1])], "chair.png", { type: "image/png" });
    const picked = pickSkuPhoto({ dataTransfer: { files: [file] } }, []);
    expect(picked.file).toBe(file);
    expect(picked.error).toBeNull();
  });

  it("accepts an image extension when the browser leaves the MIME type empty", () => {
    const file = new File([Uint8Array.from([1])], "1602DC-23-11G dining chair.png", { type: "" });
    const picked = pickSkuPhoto({ target: { files: [file] } }, []);
    expect(picked.file).toBe(file);
  });

  it("explains a file that is not an image", () => {
    const file = new File(["hello"], "1602DC-23-11G dining chair.txt", { type: "text/plain" });
    const picked = pickSkuPhoto({ target: { files: [file] } }, []);
    expect(picked.file).toBeNull();
    expect(picked.error).toBe(
      `"1602DC-23-11G dining chair.txt" isn't a supported image. Use a JPEG, PNG, or WebP file.`,
    );
  });

  it("explains an empty selection", () => {
    expect(pickSkuPhoto({ target: { files: [] } }, []).error).toMatch(/No image was added/);
  });
});

describe("saveNewSku", () => {
  const sku = {
    our_ref: "P1-FIXTURE",
    name: "Synthetic lounge chair",
    design: "P1 chair",
    opening_location_id: "205c12cb-02ed-4cfb-a010-947d35a80c54",
    opening_qty: 2,
    opening_unit_cost_zar: "300.00",
  };
  const id = "40efe82f-625a-4628-b2c2-7f6ffe950604";
  const prices = {
    stockist_inc_vat: "",
    wholesale_inc_vat: "",
    decorator_inc_vat: "",
    retail_inc_vat: "1200",
  };

  it.each(["1 200", "R1200", "-1", "30000000000"])(
    "does not create the SKU or opening stock when a price is %s",
    async (price) => {
      const fetch = vi.fn<typeof globalThis.fetch>();
      vi.stubGlobal("fetch", fetch);

      await expect(saveNewSku(sku, { ...prices, retail_inc_vat: price }, null, "0.1500"))
        .resolves.toMatchObject({ priceErrors: { retail_inc_vat: expect.any(String) } });
      expect(fetch).not.toHaveBeenCalled();
    },
  );

  it.each([
    { priceStatus: 422, photoStatus: 200, failures: ["prices"] },
    { priceStatus: 200, photoStatus: 500, failures: ["photo"] },
    { priceStatus: 422, photoStatus: 500, failures: ["prices", "photo"] },
    { priceStatus: 200, photoStatus: 200, failures: [] },
  ])("returns the created SKU after price $priceStatus and photo $photoStatus", async ({ priceStatus, photoStatus, failures }) => {
    const fetch = vi.fn<typeof globalThis.fetch>()
      .mockResolvedValueOnce(Response.json({ id }, { status: 201 }))
      .mockResolvedValueOnce(Response.json({ id }, { status: priceStatus }))
      .mockResolvedValueOnce(Response.json({ id }, { status: photoStatus }));
    vi.stubGlobal("fetch", fetch);
    const photo = new File(["fixture"], "test.png", { type: "image/png" });

    await expect(saveNewSku(sku, { ...prices, stockist_inc_vat: "0" }, photo, "0.1500"))
      .resolves.toEqual({ id, failures });
    expect(fetch.mock.calls.map(([url, request]) => [url, request?.method])).toEqual([
      ["/api/v1/skus", "POST"],
      [`/api/v1/skus/${id}`, "PATCH"],
      [`/api/v1/skus/${id}/photo`, "POST"],
    ]);
    expect(fetch.mock.calls[0]?.[1]?.body).toBe(JSON.stringify(sku));
    expect(fetch.mock.calls[1]?.[1]?.body).toBe('{"stockist_inc_vat":"0.00","retail_inc_vat":"1200.00"}');
  });
});
