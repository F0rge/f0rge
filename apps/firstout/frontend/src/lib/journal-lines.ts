import type { AccountOption, CreateJournalLinePayload, Journal } from "./api";
import { formatZarCents, incVatToExVat, normalizeMoneyInput } from "./money";

export type Line = { key: number; account: string; debit: string; credit: string; vat: boolean };
export const blankLine = (key: number): Line => ({ key, account: "", debit: "", credit: "", vat: false });
export function selectJournalAccount(
  account: Pick<AccountOption, "id" | "tax_treatment"> | null | undefined,
) {
  return { account: account?.id ?? "", vat: account?.tax_treatment === "vat15" };
}
export function copiedLines(source: Journal): Line[] {
  return source.lines.map((l, key) => ({
    key,
    account: l.account_id,
    debit: Number(l.debit_zar) ? formatZarCents(l.debit_zar) : "",
    credit: Number(l.credit_zar) ? formatZarCents(l.credit_zar) : "",
    vat: false,
  }));
}
/** Blank is the unused side. Invalid input must never become a valid zero. */
export function journalCents(raw: string): number | null {
  if (!raw.trim()) return 0;
  const value = normalizeMoneyInput(raw.trim().replace(/^R\s*/i, ""));
  if (!value || !/^\d{1,12}(?:\.\d{1,2})?$/.test(value)) return null;
  return Math.round(Number(value) * 100);
}
/** Empty added rows and formatting on blur do not change the draft. */
export function journalDraftLinesChanged(current: Line[], initial: Line[]) {
  function values(lines: Line[]) {
    return lines
      .filter(({ account, debit, credit, vat }) => account || debit || credit || vat)
      .map(({ account, debit, credit, vat }) => [
        account, debit ? journalCents(debit) ?? debit : "", credit ? journalCents(credit) ?? credit : "", vat,
      ]);
  }
  return JSON.stringify(values(current)) !== JSON.stringify(values(initial));
}
export function lineAmounts(line: Line, rate: string) {
  const debit = journalCents(line.debit),
    credit = journalCents(line.credit);
  if (debit === null || credit === null || debit > 0 === credit > 0) return null;
  const gross = debit + credit;
  const net = line.vat ? Math.round(incVatToExVat(gross / 100, rate) * 100) : gross;
  return { debit, credit, gross, net, tax: gross - net };
}
export function journalPayload(lines: Line[], rate: string, vatId?: string) {
  let debit = 0,
    credit = 0,
    valid = lines.length >= 2;
  const result: CreateJournalLinePayload[] = [];
  for (const line of lines) {
    const amounts = lineAmounts(line, rate);
    if (!amounts) {
      valid = false;
      continue;
    }
    debit += amounts.debit;
    credit += amounts.credit;
    if (!line.account || (line.vat && !vatId)) valid = false;
    const add = (id: string, cents: number) =>
      result.push({ account_id: id, [amounts.debit ? "debit_zar" : "credit_zar"]: (cents / 100).toFixed(2) });
    add(line.account, amounts.net);
    if (amounts.tax && vatId) add(vatId, amounts.tax);
  }
  return { debit, credit, balanced: debit === credit && debit > 0, valid, lines: result };
}
