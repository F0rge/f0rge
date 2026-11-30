export function PublicEmailLink({ address }: { address: string }) {
  const recipient = encodeURIComponent(address).replaceAll("%40", "@");
  const label = address.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");

  // Cloudflare reads these comments in the HTML before the browser renders the link.
  return <span dangerouslySetInnerHTML={{
    __html: `<!--email_off--><a class="break-all underline underline-offset-4" href="mailto:${recipient}">${label}</a><!--/email_off-->`,
  }} />;
}
