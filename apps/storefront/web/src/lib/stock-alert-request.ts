import { NextRequest, NextResponse } from "next/server";
import { CustomerAuthError, customerMedusaFetch, getCustomerContext } from "@/lib/customer-auth";
import { isSameOrigin } from "@/lib/same-origin";

function reply(body: Record<string, string>, status: number) {
  return NextResponse.json(body, { status, headers: { "Cache-Control": "private, no-store" } });
}

// Both forms send just a variant and email, or a confirmation token.
const maxBodyBytes = 4096;
const tooLarge = Symbol("stock alert request too large");
async function readStockAlertBody(request: NextRequest) {
  if (Number(request.headers.get("content-length")) > maxBodyBytes) return tooLarge;
  const reader = request.body?.getReader();
  if (!reader) return null;
  const buffer = new Uint8Array(maxBodyBytes);
  let size = 0;
  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      if (size + value.byteLength > maxBodyBytes) {
        await reader.cancel();
        return tooLarge;
      }
      buffer.set(value, size);
      size += value.byteLength;
    }
    return JSON.parse(new TextDecoder().decode(buffer.subarray(0, size)));
  } catch {
    return null;
  } finally {
    reader.releaseLock();
  }
}

export async function stockAlertRequest(request: NextRequest, action: "subscribe" | "confirm") {
  if (!isSameOrigin(request) || request.headers.get("sec-fetch-site") === "cross-site") {
    return reply({ message: "Invalid request origin." }, 403);
  }
  if (request.headers.get("content-type")?.split(";")[0].trim().toLowerCase() !== "application/json") {
    return reply({ message: "Use a JSON request." }, 415);
  }
  const incoming = await readStockAlertBody(request);
  if (incoming === tooLarge) return reply({ message: "Stock alert request is too large." }, 413);
  if (!incoming || typeof incoming !== "object" || Array.isArray(incoming)) {
    return reply({ message: "Invalid stock alert request." }, 400);
  }
  const confirm = action === "confirm";
  try {
    let customer = null;
    let body: Record<string, string>;
    if (confirm) {
      if (typeof incoming.token !== "string" || !/^[A-Za-z0-9._-]{20,256}$/.test(incoming.token)) {
        return reply({ message: "This confirmation link is invalid or has expired." }, 400);
      }
      body = { token: incoming.token };
    } else {
      if (typeof incoming.variant_id !== "string" || incoming.variant_id.length > 128 || !/^variant_[A-Za-z0-9_-]+$/.test(incoming.variant_id)) {
        return reply({ message: "Choose a valid product option." }, 400);
      }
      customer = await getCustomerContext();
      body = { variant_id: incoming.variant_id };
      if (!customer) {
        if (incoming.email === undefined) return reply({ message: "Please sign in again or enter your email address." }, 401);
        const email = typeof incoming.email === "string" ? incoming.email.trim() : "";
        if (email.length > 254 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) return reply({ message: "Enter a valid email address." }, 400);
        body.email = email;
      }
    }
    const result = await customerMedusaFetch(customer, confirm ? "/store/stock-alerts/confirm" : "/store/stock-alerts", "POST", body);
    const expectedStatus = customer || confirm ? "active" : "pending";
    if (result.status === (confirm ? 200 : 202) && result.payload.status === expectedStatus) return reply({ status: expectedStatus }, result.status);
    switch (result.status) {
      case 400: return reply({ message: confirm ? "This confirmation link is invalid or has expired." : "Check your email address and product option." }, 400);
      case 401: return reply({ message: "Please sign in again to use your account email." }, 401);
      case 404: return reply({ message: "This piece is no longer available in the shop." }, 404);
      case 409: return reply({ message: "This option is available now. Refresh the page to see the latest stock." }, 409);
      case 429: return reply({ message: "Too many requests. Please try again later." }, 429);
    }
  } catch (error) {
    if (error instanceof CustomerAuthError && error.status === 401) return reply({ message: "Please sign in again to use your account email." }, 401);
  }
  return reply({ message: "Stock alerts are temporarily unavailable. Please try again." }, 503);
}
