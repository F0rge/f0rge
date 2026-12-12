import { roundHalfUp } from "@/lib/money";

/** One bill form line, as typed. "standard" adds the team's VAT rate. */
export type BillLineInput = { qty: number | ""; unit_amount: string; vat?: "none" | "standard" };

/** Qty x unit, rounded to cents as the server rounds each line; null while incomplete. */
export function billLineAmount(line: BillLineInput): number | null {
  const unit = Number(line.unit_amount);
  if (typeof line.qty !== "number" || !(line.qty > 0) || !line.unit_amount.trim() || !(unit > 0)) return null;
  return roundHalfUp(line.qty * unit);
}

/** The line's VAT, rounded to cents per line as the server does. */
export function billLineVat(line: BillLineInput, vatRate: string): number {
  const net = billLineAmount(line);
  return net === null || line.vat !== "standard" ? 0 : roundHalfUp(net * Number(vatRate));
}

const toCents = (value: number) => Math.round(value * 100);

/**
 * Net, VAT and total are sums of the rounded lines. `fxToZar` is null for a rand bill;
 * a foreign bill without a usable rate has no ZAR total yet.
 */
export function billTotals(
  lines: BillLineInput[],
  fxToZar: string | null,
  vatRate = "0",
): { net: number; vat: number; total: number; totalZar: number | null } {
  const net = lines.reduce((sum, line) => sum + toCents(billLineAmount(line) ?? 0), 0);
  const vat = lines.reduce((sum, line) => sum + toCents(billLineVat(line, vatRate)), 0);
  const total = (net + vat) / 100;
  const fx = fxToZar === null ? 1 : Number(fxToZar.trim() || Number.NaN);
  return { net: net / 100, vat: vat / 100, total, totalZar: fx > 0 ? roundHalfUp(total * fx) : null };
}
