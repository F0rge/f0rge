"use client";

import { useUser } from "@clerk/nextjs";
import { Button } from "@f0rge/ui";
import { TextInput } from "@f0rge/ui/forms";
import Link from "next/link";
import { useState, type FormEvent } from "react";
import type { MedusaVariant } from "@/lib/medusa";
import { variantChoices } from "@/lib/product-variants";

interface StockAlertProps {
  variant: MedusaVariant;
  productTitle: string;
  availability: string;
}

export function StockAlert({ clerkConfigured, ...props }: StockAlertProps & { clerkConfigured: boolean }) {
  return clerkConfigured ? <AccountStockAlert {...props} /> : <StockAlertForm {...props} />;
}

function AccountStockAlert(props: StockAlertProps) {
  const { user, isLoaded } = useUser();
  if (!isLoaded) return <p aria-live="polite">Loading stock alerts…</p>;
  return <StockAlertForm key={user?.id ?? "guest"} {...props} signedIn={!!user} accountEmail={user?.primaryEmailAddress?.emailAddress} />;
}

function StockAlertForm({ variant, productTitle, availability, signedIn = false, accountEmail }: StockAlertProps & { signedIn?: boolean; accountEmail?: string }) {
  const [email, setEmail] = useState("");
  const [state, setState] = useState<"idle" | "saving" | "pending" | "active">("idle");
  const [error, setError] = useState("");
  const choice = Object.values(variantChoices(variant)).join(", ");
  const piece = choice ? `${productTitle} (${choice})` : productTitle;
  const done = state === "pending" || state === "active";

  async function subscribe(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (state !== "idle") return;
    setState("saving");
    setError("");
    try {
      const response = await fetch("/api/stock-alerts", {
        method: "POST", headers: { "content-type": "application/json" },
        body: JSON.stringify({ variant_id: variant.id, ...(signedIn ? {} : { email }) }),
      });
      const result = await response.json();
      if (!response.ok || (result.status !== "active" && result.status !== "pending")) {
        throw new Error(result.message || "We couldn’t save your request. Please try again.");
      }
      setState(result.status);
    } catch (reason) {
      setState("idle");
      setError(reason instanceof Error && !(reason instanceof TypeError) ? reason.message : "We couldn’t save your request. Please try again.");
    }
  }

  return <section className="space-y-3 rounded-xl border bg-muted/40 p-5 md:p-6" aria-label="Stock alert">
    <div aria-live="polite" aria-atomic="true">
      <h2 className="font-serif text-3xl">{state === "pending" ? "Check your inbox" : state === "active" ? "You’re on the list" : availability}</h2>
      <p className="mt-1 text-sm text-muted-foreground">{state === "pending" ? `Check your inbox at ${email.trim()} for a confirmation link to activate this stock alert.`
        : state === "active" ? `We’ll email you when ${piece} is available.`
          : signedIn ? `We’ll email ${accountEmail || "your account address"} when this option is available.` : "We’ll email you when this option is available."}</p>
    </div>
    {!done && <form onSubmit={subscribe} className="space-y-2">
      <div className="flex flex-col items-stretch gap-2 sm:flex-row sm:items-end">
        {!signedIn && <TextInput label="Email address" placeholder="you@example.com" type="email" name="email" autoComplete="email" maxLength={254}
          className="min-w-0 flex-1" required value={email} onChange={(event) => setEmail(event.currentTarget.value)} disabled={state === "saving"} />}
        <Button type="submit" size="lg" disabled={state === "saving"}>{state === "saving" ? "Saving…" : "Email me when available"}</Button>
      </div>
      <p className="text-xs text-muted-foreground">Resend processes your email in the United States for this alert. <Link href="/policies/privacy#outside-south-africa" className="underline underline-offset-2">Privacy policy</Link></p>
      {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
    </form>}
  </section>;
}
