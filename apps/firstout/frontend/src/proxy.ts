import { clerkMiddleware } from "@clerk/nextjs/server";
import { NextRequest, NextResponse, type NextFetchEvent } from "next/server";
import { frontendHeaders } from "./lib/frontend-headers";
import { frontendHost } from "./lib/tenant-host";

function forward(request: NextRequest) {
  const headers = frontendHeaders(
    request.headers,
    process.env.NODE_ENV !== "production" ||
      process.env.FIRSTOUT_ALLOW_LOCAL_HOSTS === "true",
    process.env.FRONTEND_PROXY_SECRET,
  );
  if (!headers) return new NextResponse("Unknown host", { status: 404 });
  return NextResponse.next({ request: { headers } });
}
// The API enforces staff membership and explicit customer access separately.
const withClerk = clerkMiddleware((_auth, request) => forward(request));
export default function proxy(request: NextRequest, event: NextFetchEvent) {
  // Railway probes use healthcheck.railway.app, outside the tenant host allowlist.
  // Expose only a static liveness response; application routes keep the host guard.
  if (request.method === "GET" && request.nextUrl.pathname === "/healthz") {
    return NextResponse.json({ status: "ok" }, { headers: { "Cache-Control": "no-store" } });
  }
  const host = frontendHost(
    request.headers.get("host"),
    process.env.NODE_ENV !== "production" ||
      process.env.FIRSTOUT_ALLOW_LOCAL_HOSTS === "true",
  );
  if (!host) return new NextResponse("Unknown host", { status: 404 });

  // Clerk allows the public demo on the apex domain and rejects the www alias.
  if (
    host === "www.firstout.co.za" &&
    request.nextUrl.pathname === "/" &&
    (request.method === "GET" || request.method === "HEAD")
  ) {
    const landing = new URL("https://firstout.co.za/");
    landing.search = request.nextUrl.search;
    return NextResponse.redirect(landing, 308);
  }
  if (process.env.NEXT_PUBLIC_CLERK_PUBLISHABLE_KEY) {
    return withClerk(request, event);
  }
  return forward(request);
}
export const config = {
  matcher: [
    "/((?!_next|.*\\.(?:png|jpg|jpeg|gif|svg|ico|css|js|woff2?)$).*)",
    "/api/:path*",
  ],
};
