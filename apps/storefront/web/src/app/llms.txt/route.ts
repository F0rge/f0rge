import { canonicalUrl, storefrontIndexable } from "@/lib/launch-indexing";
import { SHOP_CATEGORIES } from "@/lib/shop-categories";

export const dynamic = "force-dynamic";

export function GET(): Response {
  const base = process.env.NEXT_PUBLIC_BASE_URL;
  const headers = { "Cache-Control": "no-store" };
  if (!base || !storefrontIndexable()) return new Response(null, { status: 404, headers });

  const link = (name: string, path: string) => `- [${name}](${canonicalUrl(base, path)})`;
  const text = [
    "# DasKasas",
    "",
    "> Shop DasKasas furniture online, with delivery to selected areas in Johannesburg and Pretoria. We confirm coverage and the delivery charge before you pay.",
    "",
    "## Shop",
    "",
    link("Shop all furniture", "/shop"),
    ...SHOP_CATEGORIES.map(({ name, href }) => link(name, href)),
    "",
    "## Delivery, returns and help",
    "",
    link("Delivery and collection policy", "/policies/delivery"),
    link("Return policy", "/policies/returns"),
    link("Refund policy", "/policies/refunds"),
    link("Shopping help and contact", "/help"),
    "",
  ].join("\n");

  return new Response(text, { headers: { ...headers, "Content-Type": "text/plain; charset=utf-8" } });
}
