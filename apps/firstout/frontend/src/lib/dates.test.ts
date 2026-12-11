import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";

import { addIsoDays, formatDate, formatDateTime, localIsoDate } from "./dates";

describe("localIsoDate", () => {
  beforeAll(() => {
    vi.stubEnv("TZ", "America/Los_Angeles");
  });
  afterAll(() => {
    vi.unstubAllEnvs();
  });

  it("gives the South African day just after local midnight, when UTC is still yesterday", () => {
    const justAfterMidnight = new Date("2026-11-22T22:30:00Z"); // 00:30 SAST on the 23rd
    expect(justAfterMidnight.toISOString().slice(0, 10)).toBe("2026-11-22");
    expect(localIsoDate(justAfterMidnight)).toBe("2026-11-23");
  });

  it("pads month and day", () => {
    expect(localIsoDate(new Date("2026-01-05T12:00:00Z"))).toBe("2026-01-05");
  });
});

describe("shop date display", () => {
  beforeAll(() => vi.stubEnv("TZ", "America/Los_Angeles"));
  afterAll(() => vi.unstubAllEnvs());

  it("preserves a stored date-only value", () => {
    expect(formatDate("2026-12-10")).toBe("10 Dec 2026");
  });

  it.each(["2026-12-10T22:30:00Z", "2026-12-10T22:30:00", "2026-12-10T17:30:00-05:00"])(
    "displays %s in Johannesburg",
    (value) => {
      expect(formatDate(value)).toBe("11 Dec 2026");
      expect(formatDateTime(value)).toBe("11 Dec 2026, 00:30");
    },
  );

  it("does not invent a time for a date-only value", () => {
    expect(formatDateTime("2026-12-11")).toBe("11 Dec 2026");
  });

  it("shows a placeholder for a missing date", () => {
    expect(formatDate(null)).toBe("—");
  });
});


describe("date-only arithmetic", () => {
  it("adds calendar days across a year boundary", () => {
    expect(addIsoDays("2026-12-30", 2)).toBe("2027-01-01");
  });

  it("keeps the derived due date blank when the issue date is cleared", () => {
    expect(addIsoDays("", 30)).toBe("");
  });
});
