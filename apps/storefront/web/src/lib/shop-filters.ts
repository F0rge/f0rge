import type { Availability, ListedPiece, ListedVariant } from "./medusa";
import { SHOP_CATEGORIES, type ShopCategory } from "./shop-categories";

export const AVAILABILITY_OPTIONS = [
  { value: "in-stock", label: "In stock" },
  { value: "made-to-order", label: "Made to order" },
] as const;

export const PRICE_BANDS = [
  { value: "under-7500", label: "Under R7 500", min: 0, max: 7_500 },
  { value: "7500-15000", label: "R7 500 to under R15 000", min: 7_500, max: 15_000 },
  { value: "15000-30000", label: "R15 000 to under R30 000", min: 15_000, max: 30_000 },
  { value: "30000-up", label: "R30 000 and up", min: 30_000, max: Infinity },
] as const;

const SORTS = {
  name: { label: "Name, A to Z", compare: (a: ShopMatch, b: ShopMatch) => a.title.localeCompare(b.title, "en-ZA") },
  "price-asc": { label: "Price, low to high", compare: (a: ShopMatch, b: ShopMatch) => (a.price ?? Infinity) - (b.price ?? Infinity) },
  "price-desc": { label: "Price, high to low", compare: (a: ShopMatch, b: ShopMatch) => (b.price ?? -Infinity) - (a.price ?? -Infinity) },
} as const;

export const variantHref = (href: string, variantId: string) => `${href.split("?")[0]}?variant=${encodeURIComponent(variantId)}`;

export type SortKey = keyof typeof SORTS;
type PriceBand = (typeof PRICE_BANDS)[number]["value"];
type CategoryHandle = ShopCategory["handle"];

export type ShopFilters = {
  categories: CategoryHandle[];
  price: PriceBand[];
  availability: Availability[];
  /** Slug of the selected sub-category on a category page with shelves. */
  type: string | null;
  sort: SortKey;
};

type Search = Pick<URLSearchParams, "getAll" | "get">;
export type ShopMatch = ListedPiece & { variant?: ListedVariant };

export const SORT_OPTIONS = Object.entries(SORTS).map(([value, { label }]) => ({ value, label }));
const isSort = (value: string | null): value is SortKey => value !== null && Object.hasOwn(SORTS, value);

export function readShopFilters(params: Search, showCategoryFilter: boolean, availabilityChoices: Availability[], typeChoices: string[] = []): ShopFilters {
  const sort = params.get("sort");
  const type = params.get("type");
  const categories = params.getAll("categories");
  const price = params.getAll("price");
  const availability = params.getAll("availability");
  return {
    categories: showCategoryFilter ? SHOP_CATEGORIES.map(({ handle }) => handle).filter((handle) => categories.includes(handle)) : [],
    price: PRICE_BANDS.map(({ value }) => value).filter((value) => price.includes(value)),
    availability: availabilityChoices.filter((value) => availability.includes(value)),
    type: !showCategoryFilter && type !== null && typeChoices.includes(type) ? type : null,
    sort: isSort(sort) ? sort : "name",
  };
}

export function writeShopFilters(source: URLSearchParams, filters: ShopFilters): string {
  const params = new URLSearchParams(source);
  for (const key of ["categories", "price", "availability"] as const) {
    params.delete(key);
    for (const value of filters[key]) params.append(key, value);
  }
  params.delete("type");
  if (filters.type) params.set("type", filters.type);
  params.delete("sort");
  if (filters.sort !== "name") params.set("sort", filters.sort);
  return params.toString();
}

export function availableShopAvailability(pieces: ListedPiece[]): Availability[] {
  return AVAILABILITY_OPTIONS.map(({ value }) => value)
    .filter((value) => pieces.some(({ variants }) => variants.some(({ availability }) => availability === value)));
}

export function shopMatches(pieces: ListedPiece[], filters: ShopFilters): ShopMatch[] {
  const hasVariantFilter = filters.price.length > 0 || filters.availability.length > 0;
  const prices = PRICE_BANDS.filter(({ value }) => filters.price.includes(value));
  const matches: ShopMatch[] = [];
  for (const piece of pieces) {
    if (filters.type && subcategorySlug(piece.subcategory) !== filters.type) continue;
    if (filters.categories.length && !piece.categories?.some(({ handle }) => filters.categories.some((selected) => selected === handle))) continue;
    if (!hasVariantFilter) {
      matches.push(piece);
      continue;
    }
    const matching = piece.variants.filter(({ price, availability }) =>
      (!filters.availability.length || (availability !== null && filters.availability.includes(availability))) &&
      (!prices.length || (price !== null && prices.some(({ min, max }) => price >= min && price < max))));
    const variant = matching.find(({ availability }) => availability !== null) ?? matching[0];
    if (!variant) continue;
    matches.push({
      ...piece, price: variant.price, priceLabel: variant.priceLabel,
      href: piece.variants.length > 1 ? variantHref(piece.href, variant.id) : piece.href,
      variant,
    });
  }
  return matches.sort(SORTS[filters.sort].compare);
}

type FilterGroup = "categories" | "price" | "availability";

export function shopFacetCount<Group extends FilterGroup>(pieces: ListedPiece[], filters: ShopFilters, group: Group, value: ShopFilters[Group][number]): number {
  return shopMatches(pieces, { ...filters, sort: "name", [group]: [value] }).length;
}

/** URL slug of a sub-category name: "Dining chairs" -> "dining-chairs". Empty for no name. */
export const subcategorySlug = (name = "") =>
  name.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

/** A name inside a sentence: "Dining Room" -> "dining room", "TV units" stays. */
export const inSentence = (name: string) => name.replace(/\b[A-Z](?=[a-z])/g, (letter) => letter.toLowerCase());

export type ShelfType = { slug: string; name: string };
export type Shelf = ShelfType & { pieces: ShopMatch[] };

/** The sub-categories of a category's pieces, or none when fewer than two: shelves need at least two. */
export function shelfTypes(pieces: ListedPiece[]): ShelfType[] {
  // ponytail: names that share a slug ("TV units", "Tv units") share the shelf and its first name.
  const types = new Map<string, string>();
  for (const { subcategory } of pieces) {
    const slug = subcategorySlug(subcategory);
    if (slug && !types.has(slug)) types.set(slug, subcategory!);
  }
  return types.size > 1 ? [...types].map(([slug, name]) => ({ slug, name })) : [];
}

/** Matching pieces grouped by sub-category, largest first, then by name; unassigned pieces last as "More pieces". */
export function shopShelves(matches: ShopMatch[], types: ShelfType[]): Shelf[] {
  const shelves = new Map<string, Shelf>();
  for (const piece of matches) {
    const type = types.find(({ slug }) => slug === subcategorySlug(piece.subcategory)) ?? { slug: "", name: "More pieces" };
    const shelf = shelves.get(type.slug) ?? { ...type, pieces: [] };
    shelf.pieces.push(piece);
    shelves.set(type.slug, shelf);
  }
  return [...shelves.values()].sort((a, b) => (!a.slug ? 1 : !b.slug ? -1 : 0) ||
    b.pieces.length - a.pieces.length || a.name.localeCompare(b.name, "en-ZA"));
}
