export type StockAlertPiece = {
  name: string;
  variantLabel: string;
  variantId: string;
  handle: string;
  imageUrls?: string[];
};

export type StockAlertEmail = { subject: string; html: string; text: string };

export function stockAlertMailConfig(env = process.env) {
  const apiKey = env.STOREFRONT_RESEND_API_KEY?.trim();
  const from = env.STOREFRONT_RESEND_FROM?.trim();
  const publicUrl = env.STOREFRONT_STOCK_ALERT_PUBLIC_URL ?? env.STOREFRONT_PUBLIC_URL;
  if (!apiKey || !from || !publicUrl) return null;
  const url = new URL(publicUrl);
  if (url.protocol !== "https:" || url.pathname !== "/" || url.search || url.hash || url.username || url.password) {
    throw new Error("Stock alerts need an HTTPS storefront origin.");
  }
  return { apiKey, from, origin: url.origin };
}

function escapeHtml(value: string) {
  return value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;").replace(/'/g, "&#39;");
}

function productImage(value: string | undefined, origin: string) {
  if (!value) return null;
  try {
    const url = new URL(value);
    const railwayHost = process.env.RAILWAY_PUBLIC_DOMAIN;
    const allowed = [origin, "https://medusa.firstout.co.za", railwayHost && `https://${railwayHost}`];
    return url.protocol === "https:" && !url.username && !url.password && !url.search &&
      !url.hash && allowed.includes(url.origin) ? url.href : null;
  } catch { return null; }
}

export function renderStockAlertEmail(
  kind: "confirmation" | "restock", piece: StockAlertPiece, origin: string, confirmationToken?: string,
): StockAlertEmail {
  const name = piece.name.replace(/[\r\n\t]+/g, " ").trim();
  const confirming = kind === "confirmation";
  if (confirming && !confirmationToken) throw new Error("Missing stock alert confirmation token");
  const url = confirming ? new URL("/stock-alerts/confirm", origin)
    : new URL(`/product/${encodeURIComponent(piece.handle.replace(/^firstout-(?!group-)/, ""))}`, origin);
  if (confirming) url.hash = new URLSearchParams({ token: confirmationToken! }).toString();
  else url.searchParams.set("variant", piece.variantId);
  const title = confirming ? "Confirm your stock alert" : "Back in stock";
  const subject = confirming ? `Confirm your ${name} stock alert` : `${name} is back in stock at DasKasas`;
  const intro = confirming ? `You asked us to email you when ${name} is available. Confirm your email address to receive this alert.`
    : `${name} is available again. Visit the product page for the latest availability.`;
  const preheader = confirming ? `Confirm your email address to get a one-time alert for ${name}.`
    : `${name} is available again. View the piece at DasKasas.`;
  const button = confirming ? "Review your stock alert" : `View ${name}`;
  const footer = confirming ? "If you didn’t request this alert, you can ignore this email."
    : "You asked for this one-time email when this piece was out of stock.";
  const text = ["DasKasas", title, intro, `${name}\n${piece.variantLabel}`, `${button}\n${url.href}`,
    footer, "DasKasas · Bedford Square, Bedfordview"].join("\n\n");
  const image = piece.imageUrls?.map(candidate => productImage(candidate, origin)).find(Boolean);
  const html = `<!doctype html>
<html lang="en-ZA" xmlns="http://www.w3.org/1999/xhtml">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <meta name="color-scheme" content="light">
  <title>${escapeHtml(title)} | DasKasas</title>
</head>
<body style="margin:0;padding:0;background-color:#edece7;color:#22221f;font:16px/1.55 Arial,Helvetica,sans-serif;-webkit-text-size-adjust:100%;">
  <div aria-hidden="true" style="display:none;font-size:1px;line-height:1px;color:#edece7;max-height:0;max-width:0;overflow:hidden;mso-hide:all;">${escapeHtml(preheader)}</div>
  <table role="presentation" border="0" cellpadding="0" cellspacing="0" width="100%" bgcolor="#edece7" style="width:100%;background-color:#edece7;">
    <tr><td align="center" style="padding:24px 12px;">
      <!--[if mso]><table role="presentation" cellpadding="0" cellspacing="0" border="0" width="590" align="center"><tr><td><![endif]-->
      <table role="presentation" border="0" cellpadding="0" cellspacing="0" width="100%" bgcolor="#ffffff" style="max-width:590px;width:100%;background-color:#ffffff;color:#22221f;text-align:left;">
        <tr><td align="center" style="padding:24px;border-bottom:1px solid #e8e5dc;">
          <img src="${escapeHtml(new URL("/brand/dk-champagne.png", origin).href)}" width="58" height="31" alt="DasKasas" style="display:block;border:0;width:58px;height:31px;font:12px Arial,sans-serif;color:#6b542c;">
        </td></tr>
        <tr><td style="padding:28px 24px 24px;font:16px/1.55 Arial,Helvetica,sans-serif;">
          <p style="margin:0 0 8px;font-weight:bold;font-size:13px;color:#59584f;">DasKasas stock alert</p>
          <h1 style="margin:0 0 14px;color:#22221f;font:normal 38px/1.1 Georgia,'Times New Roman',serif;">${escapeHtml(title)}</h1>
          <p style="margin:0 0 20px;color:#505049;">${escapeHtml(intro)}</p>
          <table role="presentation" border="0" cellpadding="0" cellspacing="0" width="100%" bgcolor="#f8f7f3" style="width:100%;background:#f8f7f3;border:1px solid #e7e4db;">
            ${image ? `<tr><td align="center" bgcolor="#ffffff"><img src="${escapeHtml(image)}" alt="${escapeHtml([name, piece.variantLabel].filter(Boolean).join(" · "))}" width="540" style="display:block;width:100%;max-width:540px;height:auto;border:0;font:15px/1.4 Arial,Helvetica,sans-serif;color:#24241f;"></td></tr>` : ""}
            <tr>
              <td valign="middle" style="padding:12px;color:#24241f;font:15px/1.4 Arial,Helvetica,sans-serif;word-break:break-word;">
                <strong>${escapeHtml(name)}</strong><br><span style="color:#5f5e55;font-size:13px;">${escapeHtml(piece.variantLabel)}</span>
              </td>
            </tr>
          </table>
          <table role="presentation" border="0" cellpadding="0" cellspacing="0" style="margin-top:20px;"><tr><td bgcolor="#242420" style="background-color:#242420;border-radius:6px;mso-padding-alt:13px 18px;">
            <a href="${escapeHtml(url.href)}" style="display:inline-block;padding:13px 18px;color:#ffffff;font:bold 15px/1.4 Arial,Helvetica,sans-serif;text-decoration:none;border-radius:6px;mso-padding-alt:0;">${escapeHtml(button)}</a>
          </td></tr></table>
        </td></tr>
        <tr><td style="padding:18px 24px 22px;border-top:1px solid #e8e5dc;color:#605f55;font:13px/1.5 Arial,Helvetica,sans-serif;">
          <p style="margin:0 0 3px;">${escapeHtml(footer)}</p><p style="margin:0;">DasKasas · Bedford Square, Bedfordview</p>
        </td></tr>
      </table>
      <!--[if mso]></td></tr></table><![endif]-->
    </td></tr>
  </table>
</body></html>`;
  return { subject, text, html };
}

export class StockAlertRateLimit extends Error {
  readonly retryAfterSeconds: number;

  constructor(retryAfter: string | null) {
    super("Stock alert email provider returned HTTP 429");
    const seconds = Number(retryAfter);
    this.retryAfterSeconds = Number.isSafeInteger(seconds) && seconds > 0 ? Math.min(seconds, 31 * 86400) : 0;
  }
}

/** The caller persists the payload and idempotency key before attempting this request. */
export async function sendStockAlertEmail(
  delivery: { email: string; message: StockAlertEmail; idempotencyKey: string },
  config: { apiKey: string; from: string }, request: typeof fetch = fetch,
): Promise<string> {
  const response = await request("https://api.resend.com/emails", {
    method: "POST", redirect: "error", signal: AbortSignal.timeout(8000),
    headers: { Authorization: `Bearer ${config.apiKey}`, "Content-Type": "application/json",
      "Idempotency-Key": delivery.idempotencyKey },
    body: JSON.stringify({ from: config.from, to: [delivery.email], ...delivery.message }),
  });
  if (response.status === 429) throw new StockAlertRateLimit(response.headers.get("retry-after"));
  if (!response.ok) throw new Error(`Stock alert email provider returned HTTP ${response.status}`);
  const result = await response.json() as { id?: unknown };
  if (typeof result.id !== "string" || !result.id) throw new Error("Stock alert email provider acknowledgement is missing");
  return result.id;
}
