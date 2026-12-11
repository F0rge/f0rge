type TokenGetter = (options?: { skipCache?: boolean }) => Promise<string | null>;
let getStaffToken: TokenGetter | null = null;
const listeners = new Set<() => void>();
export function subscribeStaffTransport(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
export const staffTransportReady = () => getStaffToken !== null;
export const staffTransportServerReady = () => false;
/** Stores a token getter, never a token; each tab resolves its own active session. */
export function setStaffTokenGetter(getter: TokenGetter | null) {
  getStaffToken = getter;
  listeners.forEach((listener) => listener());
}
/** Used only to decide whether a refused request can be retried. The API verifies the token. */
function tokenIdentity(token: string): string | null {
  try {
    const claims = JSON.parse(atob(token.split(".")[1].replace(/-/g, "+").replace(/_/g, "/")));
    const organisation = claims.o?.id || claims.org_id || claims.orgId || null;
    if (typeof claims.sid !== "string" || !claims.sid ||
        typeof claims.sub !== "string" || !claims.sub ||
        (organisation !== null && typeof organisation !== "string")) return null;
    return JSON.stringify([claims.sid, claims.sub, organisation]);
  } catch {
    return null;
  }
}
/**
 * Sends a request as the active Clerk session, staff or customer.
 *
 * Clerk keeps the session token in memory, per organisation, and renews it before it
 * expires, so a request costs no token round trip. A 401 is answered once with a new
 * token: the API reads a whole upload before it checks the token, so a slow upload can
 * outlive it. Re-sending is safe for writes too, because every staff and customer 401
 * is raised while the caller is identified, before the endpoint runs. It is never re-sent
 * as someone else: switching organisation meanwhile must not write to the other one.
 */
export async function staffFetch(
  path: string,
  options: RequestInit = {},
): Promise<Response> {
  const send = (token: string | null) => {
    const headers = new Headers(options.headers);
    if (token) headers.set("Authorization", `Bearer ${token}`);
    return fetch(path, { ...options, credentials: "include", headers });
  };
  const token = getStaffToken ? await getStaffToken() : null;
  const response = await send(token);
  if (response.status !== 401 || !token || !getStaffToken) return response;
  const identity = tokenIdentity(token);
  if (!identity) return response;
  const renewed = await getStaffToken({ skipCache: true }).catch(() => null);
  return renewed && tokenIdentity(renewed) === identity ? send(renewed) : response;
}
