import { createHash, timingSafeEqual } from "node:crypto";
import { clerkMiddleware } from "@clerk/nextjs/server";
import { NextResponse, type NextFetchEvent, type NextRequest } from "next/server";
import { isPrivatePath, robotsHeader } from "./lib/launch-indexing";
import { SHOP_CATEGORIES } from "./lib/shop-categories";

const ROBOTS_HEADER = "noindex, nofollow, noarchive";
// Old routes kept working for bookmarks and search results (F0rge/f0rge#1000).
const PERMANENT_REDIRECTS: Record<string, string> = {
  "/collections": "/shop", "/support": "/help", "/contact": "/help#contact",
};

// The old /shop?category= and ?collection= forms move to the category path; "sofas" was the guessed room.
function movedPath(url: URL): string | undefined {
  if (url.pathname !== "/shop") return PERMANENT_REDIRECTS[url.pathname];
  const handle = url.searchParams.get("category") ?? url.searchParams.get("collection");
  if (handle === null) return undefined;
  const target = handle === "sofas" ? "sofas-armchairs" : handle;
  return SHOP_CATEGORIES.some((category) => category.handle === target) ? `/shop/${target}` : "/shop";
}

function withRobotsHeader(response: NextResponse): NextResponse {
  response.headers.set("X-Robots-Tag", ROBOTS_HEADER);
  return response;
}

function unavailable(): NextResponse {
  const response = new NextResponse("Private preview access is unavailable.", { status: 503 });
  response.headers.set("Cache-Control", "no-store");
  return withRobotsHeader(response);
}

function unauthorized(): NextResponse {
  const response = new NextResponse("Authentication required.", { status: 401 });
  response.headers.set("WWW-Authenticate", 'Basic realm="DasKasas", charset="UTF-8"');
  response.headers.set("Cache-Control", "no-store");
  return withRobotsHeader(response);
}

function digest(value: string): Buffer {
  return createHash("sha256").update(value, "utf8").digest();
}

function isConfiguredCredential(value: string | undefined): value is string {
  return typeof value === "string" && value.length > 0;
}

function isHostedRuntime(): boolean {
  return process.env.STOREFRONT_RUNTIME_KIND === "hosted" ||
    ["RAILWAY_ENVIRONMENT_NAME", "RAILWAY_PROJECT_ID", "RAILWAY_SERVICE_ID"]
      .some((name) => Boolean(process.env[name]));
}

function isAuthorized(request: NextRequest, username: string, password: string): boolean {
  const authorization = request.headers.get("authorization") ?? "";
  const match = /^Basic\s+([A-Za-z0-9+/]+={0,2})$/i.exec(authorization);
  if (!match) return false;

  const encoded = match[1];
  const decoded = Buffer.from(encoded, "base64");
  if (decoded.toString("base64").replace(/=+$/, "") !== encoded.replace(/=+$/, "")) return false;

  const separator = decoded.indexOf(":");
  if (separator < 0) return false;

  const suppliedUsername = decoded.subarray(0, separator).toString("utf8");
  const suppliedPassword = decoded.subarray(separator + 1).toString("utf8");
  return timingSafeEqual(digest(suppliedUsername), digest(username)) &&
    timingSafeEqual(digest(suppliedPassword), digest(password));
}

function privatePreviewGate(request: NextRequest): NextResponse | null {
  // Railway's liveness probe receives no account or dependency information.
  if (request.nextUrl.pathname === "/api/health") return withRobotsHeader(NextResponse.next());

  // Hosted preview stays fail-closed unless this is explicitly turned off.
  // Unsetting the Basic Auth credentials without this flag still returns 503.
  if (process.env.STOREFRONT_PRIVATE_PREVIEW === "off") return null;

  // Preserve the existing local development workflow while hosted runtimes
  // fail closed even if NODE_ENV was accidentally set to development.
  if (process.env.NODE_ENV === "development" && !isHostedRuntime()) {
    return null;
  }

  const username = process.env.STOREFRONT_PREVIEW_USERNAME;
  const password = process.env.STOREFRONT_PREVIEW_PASSWORD;
  if (!isConfiguredCredential(username) || !isConfiguredCredential(password) ||
      password.length < 32 || username.includes(":")) {
    return unavailable();
  }

  if (!isAuthorized(request, username, password)) return unauthorized();
  return null;
}

function withNoIndex(result: Response | null | undefined | void, pathname = ""): NextResponse {
  const response = result || NextResponse.next();
  const headers = new Headers(response.headers);
  const robots = robotsHeader(pathname);
  if (robots) headers.set("X-Robots-Tag", robots);
  else headers.delete("X-Robots-Tag");
  if (/^\/(?:account(?:\/|$)|api\/account(?:\/|$)|order\/confirmation(?:\/|$))/.test(pathname)) {
    headers.set("Cache-Control", "private, no-store, max-age=0");
  } else if (response.status >= 300 || headers.has("Location")) headers.set("Cache-Control", "no-store");
  return new NextResponse(response.body, { status: response.status, statusText: response.statusText, headers });
}

const clerkConfigured = Boolean(
  process.env.NEXT_PUBLIC_CLERK_PUBLISHABLE_KEY &&
  process.env.CLERK_SECRET_KEY &&
  process.env.STOREFRONT_CLERK_JWT_TEMPLATE,
);
// Keys come from the environment. Passing secretKey here is a dynamic key and
// requires CLERK_ENCRYPTION_KEY, which this single-tenant app does not use.
const clerkProxy = clerkMiddleware(() => withRobotsHeader(NextResponse.next()));

// A Clerk development instance redirects every cookieless page request to its
// own noindex handshake host, so crawlers never reach a page. Public pages never
// read the session on the server; only private paths, Clerk's own routes and
// requests already carrying Clerk state need the middleware.
const CLERK_STATE = /^(?:__clerk|__session|__client_uat|__refresh)/;
function needsClerk(request: NextRequest): boolean {
  const { pathname, searchParams } = request.nextUrl;
  return isPrivatePath(pathname) || pathname.startsWith("/__clerk") ||
    request.cookies.getAll().some(({ name }) => CLERK_STATE.test(name)) ||
    [...searchParams.keys()].some((name) => CLERK_STATE.test(name));
}

export function proxy(request: NextRequest, event: NextFetchEvent) {
  // Check Basic Auth before Clerk. Clerk can answer redirect or handshake
  // requests before invoking its callback, which must never bypass this gate.
  const denied = privatePreviewGate(request);
  if (denied) return denied;
  const moved = movedPath(request.nextUrl);
  if (moved) return withNoIndex(NextResponse.redirect(new URL(moved, request.url), 308), request.nextUrl.pathname);
  if (!clerkConfigured || !needsClerk(request)) return withNoIndex(NextResponse.next(), request.nextUrl.pathname);
  return Promise.resolve(clerkProxy(request, event)).then((result) => withNoIndex(result, request.nextUrl.pathname));
}

export const config = {
  matcher: [
    "/:path*",
    "/(api|trpc)(.*)",
    "/__clerk/:path*",
  ],
};
