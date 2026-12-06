import type { Metadata } from "next";
import { publicPageMetadata } from "@/lib/storefront-metadata";
import { Listing } from "./listing";

export const dynamic = "force-dynamic";
export const metadata: Metadata = publicPageMetadata({
  title: "Shop Furniture Online",
  description: "Shop sofas, dining tables, beds and more at DasKasas. Compare prices and availability, with delivery to selected areas in Johannesburg and Pretoria.",
  path: "/shop",
});

export default function ShopPage() {
  return <Listing />;
}
