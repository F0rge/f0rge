import { staffFetch, staffTabHeader, staffTabStatusHeader } from "./staff-fetch";

const storageKey = "firstout.staff-tab";
const tabPath = "/api/v1/auth/staff-tab";
let documentTab: Promise<string> | undefined;

async function holdTabLock(tab: string, locks: LockManager): Promise<boolean> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(tab));
  const lockName = "firstout.staff-tab:" + Array.from(new Uint8Array(digest)).join(".");
  return new Promise((resolve, reject) => {
    void locks.request(lockName, { ifAvailable: true }, (lock) => {
      resolve(lock !== null);
      // The lock belongs to this document, including React remounts and same-origin
      // navigation. It is released by the browser when the document is discarded.
      if (lock) return new Promise<void>(() => {});
    }).catch(reject);
  });
}

async function allocateTab(): Promise<string> {
  const fresh = crypto.randomUUID();
  if (!navigator.locks) return fresh;
  try {
    const saved = sessionStorage.getItem(storageKey);
    const candidate = saved && /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(saved)
      ? saved
      : fresh;
    const tab = await holdTabLock(candidate, navigator.locks) ? candidate : fresh;
    if (tab !== candidate && !await holdTabLock(tab, navigator.locks)) return fresh;
    sessionStorage.setItem(storageKey, tab);
    return tab;
  } catch {
    // When storage or locks are unavailable, don't reuse an inherited credential.
    return fresh;
  }
}

export function staffTabId(): Promise<string> {
  documentTab ??= allocateTab();
  return documentTab;
}

export type TabResult = "active" | "blocked" | "legacy" | "signed-out";

export async function staffTabRequest(
  tab: string,
  action: "claim" | "takeover" | "check" | "sign-out",
  signal?: AbortSignal,
): Promise<TabResult> {
  const claim = action === "claim" || action === "takeover";
  const headers = new Headers({ [staffTabHeader]: tab });
  if (claim) headers.set("Content-Type", "application/json");
  const response = await staffFetch(action === "sign-out" ? tabPath + "/sign-out" : tabPath, {
    headers,
    method: action === "check" ? "GET" : "POST",
    body: claim ? JSON.stringify({ take_over: action === "takeover" }) : undefined,
    cache: "no-store",
    signal,
  });
  if (response.status === 204) return "active";
  if (response.status === 409 && response.headers.get(staffTabStatusHeader) === "blocked") {
    return "blocked";
  }
  // An older API can run briefly during a rollback. A missing endpoint on that
  // image means the API itself has no tab policy.
  if (response.status === 404) return "legacy";
  if (response.status === 401 || response.status === 403) return "signed-out";
  throw new Error("Firstout could not verify your tab. Try again.");
}
