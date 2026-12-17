// Which widgets a person sees, and what is saved for them. Pure.
import type { Size, WidgetKey } from "../contract";
import { holes, pack, type Item } from "./pack";

type Def = { key: WidgetKey; sizes: Size[]; size: Size };

/** The approved page, for people who may see every widget on it. */
export const APPROVED: Item[] = [
  { key: "to-order", size: "m" }, { key: "running-low", size: "m" }, { key: "sales", size: "l" }, { key: "arriving", size: "m" },
  { key: "owed", size: "m" }, { key: "best-sellers", size: "m" }, { key: "categories", size: "m" },
];
/** Added, in this order, while the approved page minus what a person may not see leaves a gap. */
const FILL: WidgetKey[] = ["orders", "stock-age", "bills", "cash", "locations"];

const gapless = (page: Item[]) => holes(pack(page, "wide"), "wide").length === 0;

/** The default page for someone who may see `defs`: the approved one without the rest, filled so no row has a gap. */
export function defaultPage(defs: Def[]): Item[] {
  const byKey = new Map(defs.map((d) => [d.key, d]));
  const page = APPROVED.filter((i) => byKey.has(i.key));
  for (const key of FILL) {
    if (gapless(page)) break;
    const d = byKey.get(key);
    if (d && !page.some((i) => i.key === key)) page.push({ key, size: d.size });
  }
  // Too few widgets to fill the row: the last one takes it.
  const last = page.at(-1);
  if (last && !gapless(page) && byKey.get(last.key)!.sizes.includes("l")) page[page.length - 1] = { ...last, size: "l" };
  return page;
}

/** Saved pages come from an older build or another hand: keep known keys once, at a size they allow. */
export function clean(raw: readonly Item[], all: Def[]): Item[] {
  const byKey = new Map(all.map((d) => [d.key, d]));
  const seen = new Set<WidgetKey>();
  return raw.flatMap((x) => {
    const d = byKey.get(x.key);
    if (!d || seen.has(d.key)) return [];
    seen.add(d.key);
    return [{ key: d.key, size: d.sizes.includes(x.size) ? x.size : d.size }];
  });
}

/**
 * `shown`: the page drawn for this person. `kept`: what stays saved (null is the default page). Saved widgets they may
 * no longer see stay in `kept`, so they come back with the permission, and are left out of `shown`.
 */
export function resolve(saved: readonly Item[] | null | undefined, all: Def[], allowed: Def[]) {
  if (!saved) return { kept: null, shown: defaultPage(allowed) };
  const kept = clean(saved, all);
  const may = new Set(allowed.map((d) => d.key));
  return { kept, shown: kept.filter((i) => may.has(i.key)) };
}

/** What to save after the shown page became `next`: hidden widgets keep their places among the shown ones. */
export function merge(kept: Item[] | null, shown: readonly Item[], next: Item[]): Item[] {
  if (!kept) return next;
  const visible = new Set(shown.map((i) => i.key));
  const rest = [...next];
  const out = kept.flatMap((i) => (visible.has(i.key) ? rest.splice(0, 1) : [i]));
  return [...out, ...rest];
}
