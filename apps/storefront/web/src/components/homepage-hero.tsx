"use client";

import Image from "next/image";
import Link from "next/link";
import { useRef, useState } from "react";
import { Button } from "@f0rge/ui";
import { SHOP_CATEGORIES } from "@/lib/shop-categories";
import { HomepageRibbon } from "./homepage-ribbon";
import styles from "./homepage-hero.module.css";

type Photography = "room" | "studio";
type Photograph = { src: string; alt: string; position?: string };

export interface FeaturedPiece {
  sku: string;
  name: string;
  href: string;
  room: Photograph;
  studio: Photograph;
}

const views = [
  { value: "room", label: "In the room" },
  { value: "studio", label: "Studio" },
] as const;

function ActionPhoto({ src }: { src: string }) {
  return <span className={styles.actionPhoto}>
    <Image src={src} alt="" fill sizes="(min-width: 1580px) 165px, (min-width: 821px) 12vw, 29vw" />
  </span>;
}

function HeroIntro() {
  const [roomsOpen, setRoomsOpen] = useState(false);
  const roomTrigger = useRef<HTMLAnchorElement>(null);

  return <header className={styles.intro} onKeyDown={(event) => {
    if (roomsOpen && event.key === "Escape") {
      event.preventDefault();
      setRoomsOpen(false);
      roomTrigger.current?.focus();
    }
  }}>
    <div className={styles.title}>
      <h1 id="hero-title">Rooms worth coming home to.</h1>
      <p>Shop DasKasas furniture online, with delivery to selected areas in Johannesburg and Pretoria.</p>
    </div>
    <div className={styles.actions}>
      <Link href="/shop" className={styles.action} data-glass-dark>
        <span className={styles.actionLabel}>Shop all<span className={styles.actionMark} aria-hidden="true">↗</span></span>
        <ActionPhoto src="/merchandising/homepage/delphine-detail.webp" />
      </Link>
      <Button
        className={`${styles.action} ${styles.browse}`}
        variant="ghost"
        type="button"
        nativeButton={false}
        render={<a href="#category-tiles-title" ref={roomTrigger} />}
        aria-expanded={roomsOpen}
        aria-controls="homepage-room-links"
        onClick={(event) => {
          event.preventDefault();
          setRoomsOpen((open) => !open);
        }}
      >
        <span className={styles.actionLabel}>Browse by room<span className={styles.actionMark} aria-hidden="true">↓</span></span>
        <ActionPhoto src="/merchandising/home-ivory-salon.webp" />
      </Button>
    </div>
    <nav id="homepage-room-links" aria-label="Browse by room" className={styles.roomLinks} hidden={!roomsOpen}>
      {SHOP_CATEGORIES.map((category) => <Link key={category.handle} href={category.href} className={styles.roomLink}>
        <span className={styles.roomPhoto}>
          <Image src={`/merchandising/category-${category.handle}.webp`} alt="" fill sizes="(min-width: 1610px) 370px, (min-width: 721px) 23vw, 45vw" />
        </span>
        <span className={styles.roomLabel}>{category.name}<span aria-hidden="true">↗</span></span>
      </Link>)}
    </nav>
  </header>;
}

function FeaturedGallery({ pieces }: { pieces: FeaturedPiece[] }) {
  const [view, setView] = useState<Photography>("room");
  const switchedView = useRef(false);

  return <section className={styles.gallery} aria-labelledby="homepage-featured-title" data-view={view}>
    <div className={styles.galleryHeader}>
      <h2 id="homepage-featured-title">Featured furniture</h2>
      <div className={styles.galleryControls} role="group" aria-label="Gallery photography">
        {views.map(({ value, label }) => <Button
          key={value}
          type="button"
          variant="ghost"
          aria-pressed={view === value}
          aria-controls="homepage-featured-pieces"
          onClick={() => {
            if (value === view) return;
            switchedView.current = true;
            setView(value);
          }}
        >{label}</Button>)}
      </div>
    </div>
    <ul id="homepage-featured-pieces" className={styles.galleryRail} data-count={pieces.length}>
      {pieces.map((piece, index) => {
        const titleId = `homepage-featured-${piece.sku}`;
        const photo = piece[view];
        const primaryRoomPhoto = view === "room" && index === 0;
        return <li className={styles.galleryCard} key={piece.sku}>
          <Link href={piece.href} className={styles.galleryProduct} aria-labelledby={titleId}>
            <div className={styles.galleryWindow}>
              <Image
                className={styles.galleryPhoto}
                style={{ objectPosition: photo.position }}
                unoptimized={view === "studio"}
                src={photo.src}
                alt={photo.alt}
                fill
                sizes={pieces.length === 1 ? "(min-width: 1650px) 1512px, 92vw"
                  : `(max-width: 720px) 75vw, (min-width: 1650px) ${index % 3 === 0 ? 630 : 435}px, ${index % 3 === 0 ? 39 : 27}vw`}
                loading={primaryRoomPhoto ? "eager" : "lazy"}
                fetchPriority={primaryRoomPhoto ? "high" : undefined}
                onLoad={({ currentTarget }) => {
                  if (switchedView.current && !window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
                    currentTarget.animate?.([{ opacity: .82 }, { opacity: 1 }], { duration: 180, easing: "ease-out" });
                  }
                }}
              />
            </div>
            <h3 id={titleId}>{piece.name}<span aria-hidden="true">↗</span></h3>
          </Link>
        </li>;
      })}
    </ul>
    <noscript><style>{`.${styles.galleryControls}{display:none}`}</style></noscript>
  </section>;
}

export function HomepageHero({ pieces }: { pieces: FeaturedPiece[] }) {
  return <section aria-labelledby="hero-title" className={styles.hero}>
    <HeroIntro />
    <HomepageRibbon pieces={pieces} />
    {pieces.length > 0 && <FeaturedGallery pieces={pieces} />}
  </section>;
}
