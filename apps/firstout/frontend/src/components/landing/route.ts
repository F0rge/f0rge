/** Only choose between the public demo and the existing authentication flow.
 * Tenant hosts and app.firstout.co.za always keep their sign-in experience. */
export function isLanding(pathname: string, hostname: string, signedIn: boolean) {
  return (
    !signedIn &&
    pathname === "/" &&
    ["firstout.co.za", "www.firstout.co.za", "localhost", "127.0.0.1"].includes(hostname)
  );
}
