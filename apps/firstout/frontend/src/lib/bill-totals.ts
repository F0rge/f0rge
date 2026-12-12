import { roundHalfUp } from "@/lib/money";

/** One bill form line, as typed. */
export type BillLineInput = { qty: number | ""; unit_amount: string };

/** Qty x unit, rounded to cents as the server rounds each line; null while incomplete. */
export function billLineAmount(line: BillLineInput): number | null {
  const unit = Number(line.unit_amount);
  if (typeof line.qty !== "number" || !(line.qty > 0) || !line.unit_amount.trim() || !(unit > 0)) return null;
  return roundHalfUp(line.qty * unit);
}

/**
 * The bill total is the sum of its rounded lines. `fxToZar` is null for a rand bill;
 * a foreign bill without a usable rate has no ZAR total yet.
 */
export function billTotals(lines: BillLineInput[], fxToZar: string | null): { total: number; totalZar: number | null } {
  const cents = lines.reduce((sum, line) => sum + Math.round((billLineAmount(line) ?? 0) * 100), 0);
  const total = cents / 100;
  const fx = fxToZar === null ? 1 : Number(fxToZar.trim() || Number.NaN);
  return { total, totalZar: fx > 0 ? roundHalfUp(total * fx) : null };
}
