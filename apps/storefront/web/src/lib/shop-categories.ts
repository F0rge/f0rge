// The four shop categories: Medusa product category handles, created by the commerce bootstrap (#1002).
export const SHOP_CATEGORIES = [
  {
    handle: "sofas-armchairs",
    name: "Sofas & Armchairs",
    blurb: "Compare straight sofas, corner sofas and armchairs for your living room.",
    href: "/shop/sofas-armchairs",
    pageCopy: {
      heading: "Find a sofa or armchair",
      title: "Sofas & Armchairs Online",
      description: "Shop straight sofas, corner sofas and armchairs at DasKasas. Compare sizes and finishes online.",
    },
  },
  {
    handle: "dining-room",
    name: "Dining Room",
    blurb: "Dining tables and chairs.",
    href: "/shop/dining-room",
    pageCopy: {
      title: "Dining Tables & Chairs Online",
      description: "Shop dining tables and chairs at DasKasas. Compare shapes, dimensions and finishes.",
    },
  },
  {
    handle: "bedroom",
    name: "Bedroom",
    blurb: "Beds, headboards and bedside tables.",
    href: "/shop/bedroom",
    pageCopy: {
      title: "Bedroom Furniture Online",
      description: "Shop beds, headboards and bedside tables at DasKasas. Check dimensions before you buy.",
    },
  },
  {
    handle: "coffee-console-tables",
    name: "Coffee & Console Tables",
    blurb: "Coffee and console tables.",
    href: "/shop/coffee-console-tables",
    pageCopy: {
      title: "Coffee & Console Tables Online",
      description: "Shop coffee and console tables at DasKasas. Compare sizes and finishes for your space.",
    },
  },
] as const;

export type ShopCategory = (typeof SHOP_CATEGORIES)[number];

export const AVANZI_SOFA_PATH = "/product/7d36b7b6-9871-44c5-b330-b808221f8005";
