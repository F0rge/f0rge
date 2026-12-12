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
