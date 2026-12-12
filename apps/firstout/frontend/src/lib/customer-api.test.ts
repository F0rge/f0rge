import { afterEach, expect, it, vi } from "vitest";
import {
  customerWritePayload,
  emptyCustomerForm,
} from "@/components/customer-form-fields";
import { createCustomer, updateCustomer } from "./api";

afterEach(() => vi.unstubAllGlobals());

it("clears blank customer fields while omitting absent PATCH fields", async () => {
  const fetch = vi.fn<typeof globalThis.fetch>().mockResolvedValue(new Response("{}"));
  vi.stubGlobal("fetch", fetch);

  await updateCustomer("customer", {
    email: "",
    phone: " ",
    vat_number: "",
    billing_address: "  ",
    on_hold_reason: "",
  });

  const [, request] = fetch.mock.calls[0];
  expect(request).toMatchObject({ method: "PATCH" });
  expect(JSON.parse(String(request?.body))).toEqual({
    email: null,
    phone: null,
    vat_number: null,
    billing_address: null,
    on_hold_reason: null,
  });
});

it.each([
  { creditLimit: "", canEditCredit: true, expected: { credit_limit: null, on_hold: false, on_hold_reason: null } },
  { creditLimit: "0", canEditCredit: true, expected: { credit_limit: "0", on_hold: false, on_hold_reason: null } },
  { creditLimit: "", canEditCredit: false, expected: {} },
])("serializes the credit fields for limit '$creditLimit' and credit access $canEditCredit", async ({
  creditLimit,
  canEditCredit,
  expected,
}) => {
  const fetch = vi.fn<typeof globalThis.fetch>().mockResolvedValue(new Response("{}"));
  vi.stubGlobal("fetch", fetch);
  const form = {
    ...emptyCustomerForm,
    name: "Synthetic customer",
    email: undefined,
    phone: undefined,
    vat_number: undefined,
    billing_address: undefined,
    credit_limit: creditLimit,
  };

  await updateCustomer("customer", customerWritePayload(form, canEditCredit));

  const [, request] = fetch.mock.calls[0];
  expect(JSON.parse(String(request?.body))).toEqual({
    name: "Synthetic customer",
    customer_type: "retail",
    price_classification: "Retail",
    price_tier: "standard",
    payment_terms_days: null,
    price_list_id: null,
    ...expected,
  });
});

it("keeps explicit PATCH nulls and omits blank contact fields on create", async () => {
  const fetch = vi.fn<typeof globalThis.fetch>().mockImplementation(async () => new Response("{}"));
  vi.stubGlobal("fetch", fetch);

  await updateCustomer("customer", {
    email: null,
    phone: " 555 0100 ",
    vat_number: null,
    billing_address: null,
    credit_limit: null,
    on_hold_reason: null,
  });
  await createCustomer({ name: " New Customer ", email: "", phone: " " });

  expect(JSON.parse(String(fetch.mock.calls[0][1]?.body))).toEqual({
    email: null,
    phone: "555 0100",
    vat_number: null,
    billing_address: null,
    credit_limit: null,
    on_hold_reason: null,
  });
  expect(JSON.parse(String(fetch.mock.calls[1][1]?.body))).toEqual({ name: "New Customer" });
});
