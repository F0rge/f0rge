export const STAFF_IDLE_TIMEOUT_MS = 60 * 60_000;
export const STAFF_IDLE_WARNING_MS = 5 * 60_000;

export type StaffIdleState =
  | { kind: "active" }
  | { kind: "warning"; seconds: number }
  | { kind: "expired" };

const activityEvents = ["pointerdown", "keydown", "wheel", "click"] as const;

export function observeStaffIdleSession(
  sessionId: string,
  update: (state: StaffIdleState) => void,
) {
  const storageKey = `firstout.staff-idle:${sessionId}`;

  function storedDeadline(): number | null {
    try {
      const value = Number(window.localStorage.getItem(storageKey));
      return Number.isFinite(value) && value > 0 ? value : null;
    } catch {
      return null;
    }
  }

  function storeDeadline(value: number) {
    try {
      window.localStorage.setItem(storageKey, String(value));
    } catch {
      // The current page still enforces the deadline when storage is unavailable.
    }
  }

  const saved = storedDeadline();
  let deadline = saved ?? Date.now() + STAFF_IDLE_TIMEOUT_MS;
  if (saved === null) storeDeadline(deadline);
  let timeout: ReturnType<typeof setTimeout>;
  let state: StaffIdleState | undefined;

  function remainingTime() {
    // A background tab may wake before its queued storage event is delivered.
    deadline = Math.max(deadline, storedDeadline() ?? 0);
    return deadline - Date.now();
  }

  function checkDeadline() {
    clearTimeout(timeout);
    if (state?.kind === "expired") return;
    const remaining = remainingTime();

    if (remaining <= 0) {
      state = { kind: "expired" };
      update(state);
    } else if (remaining <= STAFF_IDLE_WARNING_MS) {
      const seconds = Math.ceil(remaining / 1000);
      if (state?.kind !== "warning" || state.seconds !== seconds) {
        state = { kind: "warning", seconds };
        update(state);
      }
      timeout = setTimeout(checkDeadline, remaining % 1000 || 1000);
    } else {
      if (state?.kind !== "active") {
        state = { kind: "active" };
        update(state);
      }
      timeout = setTimeout(checkDeadline, remaining - STAFF_IDLE_WARNING_MS);
    }
  }

  function restart() {
    deadline = Date.now() + STAFF_IDLE_TIMEOUT_MS;
    storeDeadline(deadline);
    checkDeadline();
  }

  function onActivity(event: Event) {
    if (!event.isTrusted || document.visibilityState === "hidden" || state?.kind === "expired") return;
    if (remainingTime() <= STAFF_IDLE_WARNING_MS) checkDeadline();
    else restart();
  }

  function onStorage(event: StorageEvent) {
    if (event.key === storageKey) checkDeadline();
  }

  for (const event of activityEvents) {
    window.addEventListener(event, onActivity, { passive: true, capture: true });
  }
  window.addEventListener("focus", checkDeadline);
  window.addEventListener("pageshow", checkDeadline);
  window.addEventListener("storage", onStorage);
  document.addEventListener("visibilitychange", checkDeadline);
  checkDeadline();

  return {
    staySignedIn() {
      if (state?.kind === "expired" || remainingTime() <= 0) checkDeadline();
      else restart();
    },
    dispose() {
      clearTimeout(timeout);
      for (const event of activityEvents) window.removeEventListener(event, onActivity, true);
      window.removeEventListener("focus", checkDeadline);
      window.removeEventListener("pageshow", checkDeadline);
      window.removeEventListener("storage", onStorage);
      document.removeEventListener("visibilitychange", checkDeadline);
    },
  };
}

export function formatIdleCountdown(seconds: number) {
  return `${String(Math.floor(seconds / 60)).padStart(2, "0")}:${String(seconds % 60).padStart(2, "0")}`;
}
