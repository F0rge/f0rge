/**
 * Rand amounts in the browser: display formatting and parsing. Sale documents are
 * priced by the server (Firstout ADR 0001). The browser holds no VAT rate (ADR 0003):
 * callers pass a document's stored `vat_rate`, a preview's, or the team's setting.
 */

/**
 * Round to cents using ROUND_HALF_UP (ties away from zero), as the server's Decimal does.
 * toPrecision(15) drops float noise first: 1739.10 x 1.15 is 1999.9649999999997 in binary,
 * a tie at the cent that must round up to 1999.97.
 */
export function roundHalfUp(value: number, decimals = 2): number {
  const factor = 10 ** decimals;
  const scaled = Number((value * factor).toPrecision(15));
  return (Math.sign(scaled) * Math.round(Math.abs(scaled))) / factor;
}

const VAT_SCALE = BigInt(10_000);
const TWO = BigInt(2);

/** Team VAT rates have four decimal places and SKU price inputs are in cents. */
function vatFactor(rate: string): bigint {
  return VAT_SCALE + BigInt(Math.round(Number(rate) * Number(VAT_SCALE)));
}

/** Integer conversion matches Decimal HALF_UP even near a cent at large prices. */
function convertVat(amount: number, numerator: bigint, denominator: bigint): number {
  const cents = Math.round(Math.abs(amount) * 100);
  if (!Number.isSafeInteger(cents)) return Number.NaN;
  const converted = (BigInt(cents) * numerator + denominator / TWO) / denominator;
  return (Math.sign(amount) * Number(converted)) / 100;
}

export function exVatToIncVat(ex: number, rate: string): number {
  return convertVat(ex, vatFactor(rate), VAT_SCALE);
}

export function incVatToExVat(inc: number, rate: string): number {
  return convertVat(inc, VAT_SCALE, vatFactor(rate));
}

/** "0.1500" -> "15%". */
export function vatPercentLabel(rate: string): string {
  return `${roundHalfUp(Number(rate) * 100, 2)}%`;
}

export function formatPriceAmount(value: number): string {
  return value.toFixed(2);
}

export function parsePriceInput(value: string): number | null {
  const trimmed = value.trim();
  if (!trimmed) {
    return null;
  }
  const parsed = Number(trimmed);
  if (!Number.isFinite(parsed)) {
    return null;
  }
  return parsed;
}

export function displayPrice(value: string | null | undefined): string {
  return value ?? "—";
}

/** Accept a decimal point or decimal comma and unambiguous three-digit grouping. */
export function normalizeMoneyInput(value: string): string | null {
  const text = value.trim().replace(/[\u00a0\u202f]/g, " ");
  if (
    /^[+-]?\d{1,3}(?:,\d{3})+\.\d+$/.test(text) ||
    /^[+-]?\d{1,3}(?:,\d{3}){2,}$/.test(text)
  ) {
    return text.replace(/,/g, "");
  }

  const match = /^([+-]?)(\d{1,3}(?: \d{3})+|\d*)(?:(\.\d*|,\d{1,2}))?$/.exec(text);
  if (!match) return null;
  const [, sign, whole, decimals = ""] = match;
  const fraction = decimals.slice(1);
  if (!whole && !fraction) return null;
  return `${sign}${whole.replace(/ /g, "") || "0"}${fraction ? `.${fraction}` : ""}`;
}

function decimalParts(value: string | number | null | undefined) {
  const match = /^([+-]?)(\d+)(?:\.(\d+))?$/.exec(String(value ?? "").trim());
  if (!match) return null;
  const [, sign, digits, fraction = ""] = match;
  const whole = digits.replace(/^0+(?=\d)/, "");
  const negative = sign === "-" && (whole !== "0" || /[1-9]/.test(fraction));
  return { negative, whole, fraction };
}

/** Return a plain decimal suitable for a cents field, using Decimal's HALF_UP rule. */
export function roundDecimalToCents(value: string | number | null | undefined): string | null {
  const parts = decimalParts(value);
  if (!parts) return null;
  const { negative, whole, fraction } = parts;
  const padded = fraction.padEnd(3, "0");
  const cents = BigInt(whole + padded.slice(0, 2)) + BigInt(Number(padded[2]) >= 5 ? 1 : 0);
  const digits = cents.toString().padStart(3, "0");
  return `${negative && cents !== BigInt(0) ? "-" : ""}${digits.slice(0, -2)}.${digits.slice(-2)}`;
}

/** Keep significant decimal places from the API, including four-place source amounts. */
export function formatCurrencyAmount(
  value: string | number | null | undefined,
  currency = "ZAR",
  options?: { roundToCents: boolean },
): string {
  const parts = decimalParts(options?.roundToCents ? roundDecimalToCents(value) : value);
  if (!parts) return "—";

  const { negative, whole, fraction } = parts;
  const grouped = whole.replace(/\B(?=(\d{3})+(?!\d))/g, " ");
  const decimals = fraction.replace(/0+$/, "").padEnd(2, "0");
  const code = currency.toUpperCase();
  return `${code === "ZAR" ? "R" : code} ${negative ? "-" : ""}${grouped}.${decimals}`;
}

export function formatZarAmount(value: string | number | null | undefined): string {
  return formatCurrencyAmount(value);
}

export function formatFxGainLoss(value: string): string {
  const rounded = roundDecimalToCents(value);
  if (!rounded || rounded === "0.00") return formatZarAmount("0");
  return rounded.startsWith("-")
    ? `Loss ${formatZarAmount(rounded.slice(1))}`
    : `Gain ${formatZarAmount(rounded)}`;
}

export function formatZarCents(value: string | number | null | undefined): string {
  return formatCurrencyAmount(value, "ZAR", { roundToCents: true });
}
