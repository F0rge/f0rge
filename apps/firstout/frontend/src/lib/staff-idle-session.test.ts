import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  formatIdleCountdown,
  observeStaffIdleSession,
  STAFF_IDLE_TIMEOUT_MS,
  STAFF_IDLE_WARNING_MS,
} from "./staff-idle-session";

const minute = 60_000;
const start = 1_767_225_600_000;
const storageKey = "firstout.staff-idle:staff-session";
const warningAt = STAFF_IDLE_TIMEOUT_MS - STAFF_IDLE_WARNING_MS;

describe("staff inactivity", () => {
  const update = vi.fn();
  const storage = new Map<string, string>();
  let fakeWindow: EventTarget;
  let fakeDocument: EventTarget;
  let observers: ReturnType<typeof observeStaffIdleSession>[];

  function watch(sessionId = "staff-session") {
    const observer = observeStaffIdleSession(sessionId, update);
    observers.push(observer);
    return observer;
  }

  function activity(trusted = true) {
    const event = new Event("keydown");
    Object.defineProperty(event, "isTrusted", { value: trusted });
    fakeWindow.dispatchEvent(event);
  }

  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(start);
    update.mockClear();
    storage.clear();
    fakeWindow = Object.assign(new EventTarget(), {
      localStorage: {
        getItem: (key: string) => storage.get(key) ?? null,
        setItem: (key: string, value: string) => storage.set(key, value),
      },
    });
    fakeDocument = Object.assign(new EventTarget(), { visibilityState: "visible" });
    vi.stubGlobal("window", fakeWindow);
    vi.stubGlobal("document", fakeDocument);
    observers = [];
  });

  afterEach(() => {
    for (const observer of observers) observer.dispose();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("warns exactly five minutes before sign-out and counts down to expiry", () => {
    watch();
    vi.advanceTimersByTime(warningAt - 1);
    expect(update).toHaveBeenLastCalledWith({ kind: "active" });
    vi.advanceTimersByTime(1);
    expect(update).toHaveBeenLastCalledWith({ kind: "warning", seconds: 300 });
    vi.advanceTimersByTime(1000);
    expect(update).toHaveBeenLastCalledWith({ kind: "warning", seconds: 299 });
    vi.advanceTimersByTime(STAFF_IDLE_WARNING_MS - 1000);
    expect(update).toHaveBeenLastCalledWith({ kind: "expired" });
  });

  it("resets on genuine interaction and requires an explicit action once the dialog is due", () => {
    const observer = watch();
    vi.advanceTimersByTime(40 * minute);
    activity(false);
    expect(storage.get(storageKey)).toBe(String(start + STAFF_IDLE_TIMEOUT_MS));
    activity();
    expect(storage.get(storageKey)).toBe(String(start + 40 * minute + STAFF_IDLE_TIMEOUT_MS));
    vi.advanceTimersByTime(warningAt);
    activity();
    expect(update).toHaveBeenLastCalledWith({ kind: "warning", seconds: 300 });
    observer.staySignedIn();
    expect(update).toHaveBeenLastCalledWith({ kind: "active" });
    vi.advanceTimersByTime(warningAt - 1);
    expect(update).toHaveBeenLastCalledWith({ kind: "active" });
  });

  it("keeps the original deadline on reload and prevents restoring the previous session after expiry", () => {
    const observer = watch();
    vi.advanceTimersByTime(58 * minute);
    observer.dispose();
    const reloaded = watch();
    expect(update).toHaveBeenLastCalledWith({ kind: "warning", seconds: 120 });
    vi.setSystemTime(start + STAFF_IDLE_TIMEOUT_MS);
    fakeWindow.dispatchEvent(new Event("pageshow"));
    expect(update).toHaveBeenLastCalledWith({ kind: "expired" });
    reloaded.staySignedIn();
    activity();
    expect(update).toHaveBeenLastCalledWith({ kind: "expired" });
    expect(storage.get(storageKey)).toBe(String(start + STAFF_IDLE_TIMEOUT_MS));
  });

  it("signs out immediately after a suspension beyond expiry and starts a fresh Clerk session cleanly", () => {
    watch();
    vi.setSystemTime(start + 63 * minute);
    fakeDocument.dispatchEvent(new Event("visibilitychange"));
    expect(update).toHaveBeenLastCalledWith({ kind: "expired" });
    watch("new-session");
    expect(update).toHaveBeenLastCalledWith({ kind: "active" });
  });

  it("uses the current shared deadline when storage events have not been delivered", () => {
    watch();
    storage.set(storageKey, String(start + 110 * minute));
    vi.setSystemTime(start + 60 * minute);
    fakeWindow.dispatchEvent(new Event("focus"));
    expect(update).toHaveBeenLastCalledWith({ kind: "active" });
    vi.advanceTimersByTime(45 * minute);
    expect(update).toHaveBeenLastCalledWith({ kind: "warning", seconds: 300 });
  });

  it("uses a wall-clock deadline when browser storage is unavailable", () => {
    Object.defineProperty(fakeWindow, "localStorage", {
      get() { throw new Error("Storage is blocked"); },
    });
    watch();
    vi.advanceTimersByTime(STAFF_IDLE_TIMEOUT_MS);
    expect(update).toHaveBeenLastCalledWith({ kind: "expired" });
  });

  it("formats the countdown with leading zeroes", () => {
    expect(formatIdleCountdown(300)).toBe("05:00");
    expect(formatIdleCountdown(59)).toBe("00:59");
  });
});
