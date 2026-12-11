import { NextRequest } from "next/server";
import { expect, it } from "vitest";
import { GET } from "./route";

it("keeps the shopper on the storefront when the proxy supplies an internal request URL", () => {
  const request = new NextRequest(
    "https://0.0.0.0:8080/checkout/paystack-return?reference=fixture&trxref=fixture",
  );
  const handleReturn: (request: NextRequest) => Response = GET;

  const response = handleReturn(request);

  expect(response.status).toBe(303);
  expect(response.headers.get("Location")).toBe("/order/confirmation");
});
