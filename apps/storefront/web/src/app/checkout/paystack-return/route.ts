/** The signed webhook and verify job update payment state. The browser return only redirects. */
export function GET(): Response {
  // The reverse proxy can supply an internal origin. Keep the shopper on the storefront origin.
  return new Response(null, {
    status: 303,
    headers: { Location: "/order/confirmation" },
  });
}
