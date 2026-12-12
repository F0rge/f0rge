import type { CategoryMap } from "./api";
import type { components } from "./generated/api-schema";

type Profit = components["schemas"]["BooksProfit"];
type Amount = number | string | null;
export const cents = (value: Amount) => Math.round(Number(value) * 100);
export const sum = (values: Amount[]) => values.reduce<number>((total, n) => total + cents(n), 0) / 100;
export function percent(n: Amount, base: Amount) {
  return !Number(base) || n === null ? "—" : ((Number(n) * 100) / Number(base)).toFixed(1) + "%";
}
export function change(now: Amount, before: Amount) {
  const diff = (cents(now) - cents(before)) / 100;
  return {
    diff,
    percent: percent(Math.abs(diff), Math.abs(Number(before))),
    direction: diff > 0 ? "up" : diff < 0 ? "down" : "unchanged",
  };
}
/** A shared posting account cannot tell us how much belongs to each category. */
export function categoryMargins(profit: Profit, maps: CategoryMap[]) {
  if (!profit.cost_of_sales) return [];
  return maps.flatMap((map) => {
    if (
      maps.some((m) => m.id !== map.id && (m.sales_code === map.sales_code || m.cogs_code === map.cogs_code))
    )
      return [];
    const sales = Number(profit.income.find((l) => l.code === map.sales_code)?.amount_zar ?? 0);
    const cost = Number(profit.cost_of_sales?.find((l) => l.code === map.cogs_code)?.amount_zar ?? 0);
    const gross = (cents(sales) - cents(cost)) / 100;
    return [{ ...map, sales, cost, gross, margin: sales ? gross / sales : null }];
  });
}
export const isClearing = (code: string) => ["1130", "1140", "1150"].includes(code);
export type BalanceSide = "Dr" | "Cr";
/**
 * A debit-minus-credit balance as a bookkeeper reads it: liability, equity and income
 * accounts count credits as positive, assets and expenses count debits. A balance on the
 * unusual side keeps a minus and names the side it is on. Display only: compute with the
 * debit-minus-credit figure.
 */
export function naturalBalance(
  balance: string | number,
  type: string,
): { amount: string; side: BalanceSide | null } {
  const credit = ["liability", "equity", "income"].includes(type);
  const raw = String(balance).trim();
  const flipped = raw.startsWith("-") ? raw.slice(1) : "-" + raw;
  const amount = credit && Number(raw) !== 0 ? flipped : raw;
  return { amount, side: Number(amount) < 0 ? (credit ? "Dr" : "Cr") : null };
}
