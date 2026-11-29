"use client";

import { Button } from "@f0rge/ui";
import Link from "next/link";
import { useState } from "react";

export function ConfirmStockAlert() {
  const [state, setState] = useState<"ready" | "saving" | "active" | "expired">("ready");
  const [error, setError] = useState("");

  async function confirm() {
    if (state !== "ready") return;
    // The fragment is private to the browser. GET and mail-link previews cannot activate an alert.
    const token = new URLSearchParams(window.location.hash.slice(1)).get("token");
    if (!token) { setState("expired"); return; }
    setState("saving");
    setError("");
    try {
      const response = await fetch("/api/stock-alerts/confirm", {
        method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ token }),
      });
      const result = await response.json();
      if (response.status === 400) setState("expired");
      else if (response.ok && result.status === "active") setState("active");
      else { setState("ready"); setError(result.message || "We couldn’t confirm your alert. Please try again."); return; }
      window.history.replaceState(window.history.state, "", window.location.pathname);
    } catch {
      setState("ready");
      setError("We couldn’t confirm your alert. Please try again.");
    }
  }

  return <section className="mx-auto max-w-xl space-y-5 px-6 py-16 md:py-24">
    <div aria-live="polite" aria-atomic="true">
      <h1 className="font-serif text-4xl">{state === "active" ? "You’re on the list" : state === "expired" ? "This link is invalid or has expired" : "Confirm your stock alert"}</h1>
      <p className="mt-3 text-muted-foreground">{state === "active" ? "We’ll email you when the option you chose is available."
        : state === "expired" ? "Request a new alert on the product page." : "We’ll send you one email when the option you chose is available."}</p>
    </div>
    {state === "active" || state === "expired" ? <Link className="underline underline-offset-4" href="/shop">Return to the shop</Link>
      : <Button size="lg" onClick={() => void confirm()} disabled={state === "saving"}>{state === "saving" ? "Confirming…" : "Confirm stock alert"}</Button>}
    {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
  </section>;
}
