const timeZone = "Africa/Johannesburg";
const dateFields = { day: "numeric", month: "short", year: "numeric" } as const;
const timeFields = { hour: "2-digit", minute: "2-digit", hourCycle: "h23" } as const;
const calendarDate = new Intl.DateTimeFormat("en-ZA", { ...dateFields, timeZone: "UTC" });
const shopDate = new Intl.DateTimeFormat("en-ZA", { ...dateFields, timeZone });
const shopDateTime = new Intl.DateTimeFormat("en-ZA", { ...dateFields, ...timeFields, timeZone });
const shopTime = new Intl.DateTimeFormat("en-ZA", { ...timeFields, timeZone });
const shopIsoParts = new Intl.DateTimeFormat("en-ZA", {
  year: "numeric", month: "2-digit", day: "2-digit", timeZone,
});

const dateOnly = /^\d{4}-\d{2}-\d{2}$/;
const zoneSuffix = /(?:z|[+-]\d{2}:?\d{2})$/i;

/** Firstout's legacy timestamps without an offset are stored in UTC. */
function parseDate(iso: string): Date {
  if (dateOnly.test(iso)) return new Date(`${iso}T00:00:00Z`);
  return new Date(zoneSuffix.test(iso) ? iso : `${iso}Z`);
}

function format(iso: string | null | undefined, formatter: Intl.DateTimeFormat): string {
  if (!iso) return "—";
  const date = parseDate(iso);
  return Number.isNaN(date.getTime()) ? iso : formatter.format(date);
}

/** Calendar dates retain their day. Instants are shown on their Johannesburg day. */
export function formatDate(iso: string | null | undefined): string {
  return format(iso, iso && dateOnly.test(iso) ? calendarDate : shopDate);
}

export function formatDateTime(iso: string | null | undefined): string {
  return iso && dateOnly.test(iso) ? formatDate(iso) : format(iso, shopDateTime);
}

export function formatTime(iso: string): string {
  return format(iso, shopTime);
}

/** The ISO calendar day in Johannesburg, suitable for date inputs and API calls. */
export function localIsoDate(date: Date = new Date()): string {
  const parts = shopIsoParts.formatToParts(date);
  const year = parts.find((part) => part.type === "year")?.value;
  const month = parts.find((part) => part.type === "month")?.value;
  const day = parts.find((part) => part.type === "day")?.value;
  return `${year}-${month}-${day}`;
}

/** Calendar arithmetic using the same zero-based month convention as Date. */
export function calendarIsoDate(year: number, month: number, day: number): string {
  const date = new Date(0);
  date.setUTCFullYear(year, month, day);
  return date.toISOString().slice(0, 10);
}

export function addIsoDays(iso: string, days: number): string {
  if (!dateOnly.test(iso)) return "";
  const [year, month, day] = iso.split("-").map(Number);
  return calendarIsoDate(year, month - 1, day + days);
}
