"use client";

import { useEffect, useRef, useState } from "react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { Menu, ShoppingBag, User, X } from "lucide-react";
import { Badge, Button } from "@f0rge/ui";
import { itemCount, useBag } from "./bag";
import { SHOP_CATEGORIES } from "@/lib/shop-categories";
import { HeaderAuth } from "./header-auth";
import { BrandMark } from "./wordmark";
import { GlassPanel } from "./glass-header/glass-panel";
import { RefractionFilter } from "./glass-header/refraction";
import { useGlassMorph } from "./glass-header/use-glass-morph";
import { useNavLens } from "./glass-header/use-nav-lens";

const links = [
  ...SHOP_CATEGORIES.map(({ name, href }) => ({ label: name, href })),
  { label: "Shop all", href: "/shop" },
  { label: "Help", href: "/help" },
];

/** Bag button with the brass-on-ink count, which ticks once when the count changes. */
function BagButton({ count, loaded, expanded, onClick, header = false }: { count: number; loaded: boolean; expanded?: boolean; onClick(): void; header?: boolean }) {
  const button = useRef<HTMLButtonElement>(null);
  const seen = useRef<number | null>(null);
  useEffect(() => {
    if (!loaded) return;
    const badge = button.current?.querySelector<HTMLElement>(".glass-badge");
    if (badge && seen.current !== null && seen.current !== count) {
      badge.removeAttribute("data-tick");
      void badge.offsetWidth; // restart the animation
      badge.setAttribute("data-tick", "");
    }
    seen.current = count;
  }, [count, loaded]);
  return <Button ref={button} variant="ghost" size="icon-lg" className="glass-icon" aria-haspopup="dialog" aria-expanded={expanded}
    aria-label={`Bag, ${count} ${count === 1 ? "item" : "items"}`} onClick={onClick} data-glass-bag={header ? "" : undefined}>
    <ShoppingBag />
    {count > 0 && <Badge className="glass-badge" data-testid={header ? "bag-count" : undefined}>{count}</Badge>}
  </Button>;
}

export function SiteHeader({ clerkConfigured }: { clerkConfigured: boolean }) {
  const pathname = usePathname();
  const [menuOpen, setMenuOpen] = useState(false);
  const [handingOver, setHandingOver] = useState(false);
  const { bag, open: bagOpen, setOpen: setBagOpen } = useBag();
  const count = itemCount(bag);
  const current = (href: string) => (pathname === href ? "page" : undefined);
  const headerRef = useRef<HTMLElement>(null);
  const stripRef = useRef<HTMLDivElement>(null);
  const navRef = useRef<HTMLElement>(null);
  useGlassMorph(headerRef, stripRef);
  useNavLens(navRef, pathname);

  useEffect(() => {
    const desktop = matchMedia("(min-width: 1024px)");
    const close = () => { if (desktop.matches) setMenuOpen(false); };
    desktop.addEventListener("change", close);
    return () => desktop.removeEventListener("change", close);
  }, []);

  const openMenu = () => { setHandingOver(false); setMenuOpen(true); };
  // Only one panel at a time: the bag button inside the menu swaps the menu for the bag.
  const menuToBag = () => { setHandingOver(true); setMenuOpen(false); setBagOpen(true); };

  return <>
    <div ref={stripRef} className="bg-muted">
      <p className="mx-auto max-w-[1400px] px-4 py-3 text-center text-sm md:px-6">
        <Link href="/#visit" className="font-semibold underline-offset-4 hover:underline">Visit our showroom at Bedford Square, Bedfordview.</Link>
        <span className="hidden sm:inline"> Open seven days a week.</span>
      </p>
    </div>
    <header ref={headerRef} className="glass-header" data-glass-header>
      <div className="glass-pill">
        <span className="glass-shape" data-glass-shape aria-hidden="true" />
        <div className="glass-row">
          <Button variant="ghost" size="icon-lg" className="glass-icon glass-menu-btn glass-slide-l" aria-label="Open menu" aria-haspopup="dialog" aria-expanded={menuOpen} onClick={openMenu} data-glass-menu>
            <Menu />
          </Button>
          <Link href="/" className="glass-brand glass-slide-l" aria-label="DasKasas home" data-storefront-brand-link>
            <BrandMark loading="eager" />
          </Link>
          <nav ref={navRef} aria-label="Main navigation" className="glass-nav glass-slide-l">
            <span className="glass-lens" aria-hidden="true" />
            {links.map((link) => <Link key={link.href} href={link.href} aria-current={current(link.href)}>{link.label}</Link>)}
          </nav>
          <div className="glass-end glass-slide-r">
            <div className="glass-auth">
              <Link href="/account" className="glass-icon" aria-label="Account" aria-current={pathname.startsWith("/account") ? "page" : undefined}><User /></Link>
              {clerkConfigured && <HeaderAuth />}
            </div>
            <BagButton header count={count} loaded={bag !== null} expanded={bagOpen} onClick={() => setBagOpen(true)} />
          </div>
        </div>
      </div>
      <RefractionFilter />
    </header>

    <GlassPanel open={menuOpen} onClose={() => setMenuOpen(false)} instantClose={handingOver} returnFocus="[data-glass-menu]" className="glass-panel" aria-label="DasKasas">
      <div className="glass-panel-row">
        <Button variant="ghost" size="icon-lg" className="glass-icon" aria-label="Close" onClick={() => setMenuOpen(false)} data-autofocus><X /></Button>
        <span className="glass-brand"><BrandMark /></span>
        <BagButton count={count} loaded={bag !== null} onClick={menuToBag} />
      </div>
      <div className="glass-menu-list" data-panel-body>
        <nav aria-label="Mobile navigation">
          {links.map((link) => <Link key={link.href} href={link.href} onClick={() => setMenuOpen(false)} aria-current={current(link.href)}>{link.label}</Link>)}
          <hr />
          <Link href="/account" onClick={() => setMenuOpen(false)} aria-current={current("/account")}><User aria-hidden="true" />Account</Link>
        </nav>
        {clerkConfigured && <div className="glass-menu-auth"><HeaderAuth /></div>}
      </div>
    </GlassPanel>
  </>;
}
