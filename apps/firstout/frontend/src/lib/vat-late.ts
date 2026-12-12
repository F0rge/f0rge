import { useQuery } from "@tanstack/react-query";
import { apiFetch, type Vat201Draft } from "./api";
import { sum } from "./books-maths";
import { monthLabel } from "./books-period";
import { formatZarCents } from "./money";

type Purchase = NonNullable<Vat201Draft["control"]>["late_purchases"][number];
export type LateItemsList = (Vat201Draft["late_items"][number] | Purchase)[];

export function usePendingVat(identity: string, enabled = true) {
  return useQuery({
    queryKey: ["vat-sources", identity, "late-items"],
    queryFn: () => apiFetch<LateItemsList>("/vat201/periods/late-items"),
    enabled: !!identity && enabled,
  });
}

export function sourceLabel(from: string, to: string) {
  const first = monthLabel(from, true);
  return (from.slice(0, 4) === to.slice(0, 4) ? first.split(" ")[0] : first) + "–" + monthLabel(to, true);
}

export function vatNotices(items: LateItemsList) {
  const groups = new Map<string, LateItemsList>();
  for (const item of items) {
    // When no later period exists yet, its locked source lists it as pending.
    const id = item.target_id ?? item.source_id;
    if (!groups.has(id)) groups.set(id, []);
    groups.get(id)!.push(item);
  }
  return Array.from(groups, ([id, group]) => {
    const purchases = group.filter((item) => "amount" in item);
    const sales = group.filter((item) => "vat" in item);
    const credits = sales.filter((item) => item.credit).length;
    const invoices = sales.length - credits;
    const label = [
      invoices && `${invoices} invoice${invoices === 1 ? "" : "s"}`,
      credits && `${credits} credit note${credits === 1 ? "" : "s"}`,
      purchases.length && `${purchases.length} purchase VAT ${purchases.length === 1 ? "entry" : "entries"}`,
    ]
      .filter(Boolean)
      .join(" and ");
    const amounts = [
      sales.length && `Sales VAT ${formatZarCents(sum(sales.map((item) => item.vat)))}`,
      purchases.length && `Input VAT ${formatZarCents(sum(purchases.map((item) => item.amount)))}`,
    ].filter(Boolean).join(". ");
    // Books dismisses notices by their text. The same monthly charge can
    // recur in different locked periods and link to different returns.
    const sources = new Map(group.map((item) => [item.source_id, item]));
    const periods = Array.from(sources.values(), (s) => sourceLabel(s.source_from, s.source_to));
    const locked = periods.length === 1 ? "a VAT period that is" : "VAT periods that are";
    return {
      text: `${label} ${group.length === 1 ? "is" : "are"} dated in ${locked} already locked (${periods.join(", ")}). ${amounts}.`,
      href: "/vat201?record=" + id,
    };
  });
}
