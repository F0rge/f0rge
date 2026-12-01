"use client";

import Image from "next/image";
import Link from "next/link";
import { useId, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "@f0rge/ui";
import styles from "./closer-look.module.css";

const materials = [
  {
    sku: "P62698PC2",
    label: "Marble",
    piece: "Hamilton Dining Table",
    asset: "detail-hamilton-marble",
    position: "52% 53%",
    alt: "Rounded marble corner of the Hamilton Dining Table above a brushed gold support.",
    description: "Follow the warm brown veins to the edge of the marble. Just below that soft curve, the brushed gold finish catches the light.",
  },
  {
    sku: "P62668X2",
    label: "Weave",
    piece: "Maya Dining Chair",
    asset: "detail-maya-weave",
    position: "50% 49%",
    alt: "Grey woven upholstery along the curved back and short arm of the Maya Dining Chair.",
    description: "Maya’s back and arms form one gentle curve. Up close, you can pick out the light and dark threads in the grey fabric.",
  },
  {
    sku: "P62686PC4",
    label: "Stitching",
    piece: "Simone King Bed",
    asset: "detail-simone-stitching",
    position: "57% 51%",
    alt: "Two softly rounded stitched channels on the Antique Gold Simone headboard.",
    description: "Simone’s headboard gets its pattern from the stitching. Each curved seam leaves a fine line of shadow in the Antique Gold fabric.",
  },
];

const assetDirectory = "/merchandising/homepage";

export function CloserLook({ pieces }: { pieces: readonly { sku: string; href: string }[] }) {
  const [selectedSku, setSelectedSku] = useState<string>();
  const [originalPhotos, setOriginalPhotos] = useState<readonly string[]>([]);
  const choices = useRef<HTMLDivElement>(null);
  const id = useId();
  const available = materials.flatMap((material) => {
    const piece = pieces.find(({ sku }) => sku === material.sku);
    return piece ? [{ ...material, href: piece.href }] : [];
  });
  const selected = available.find(({ sku }) => sku === selectedSku) ?? available[0];
  if (!selected) return null;
  const useOriginalPhoto = originalPhotos.includes(selected.sku);

  function navigate(event: KeyboardEvent, index: number) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const count = available.length;
    let next;
    switch (event.key) {
      case "ArrowRight": next = (index + 1) % count; break;
      case "ArrowLeft": next = (index + count - 1) % count; break;
      case "Home": next = 0; break;
      case "End": next = count - 1; break;
      default: return;
    }
    event.preventDefault();
    setSelectedSku(available[next].sku);
    choices.current?.querySelectorAll("button")[next]?.focus();
  }

  return <section className={styles.section} aria-labelledby={`${id}-title`}>
    <div className={styles.spread}>
      <h2 className={styles.title} id={`${id}-title`}>A closer look</h2>
      <div className={styles.choices} ref={choices} role="group" aria-label="Choose a material detail">
        {available.map((material, index) => <Button
          key={material.sku}
          type="button"
          variant="ghost"
          className={styles.choice}
          aria-pressed={selected.sku === material.sku}
          aria-controls={`${id}-photo ${id}-note`}
          onClick={() => setSelectedSku(material.sku)}
          onKeyDown={(event) => navigate(event, index)}
        >
          <Image
            src={`${assetDirectory}/${material.asset}-swatch.webp`}
            alt=""
            width={26}
            height={26}
            unoptimized
          />
          {material.label}
        </Button>)}
      </div>
      <div className={styles.visual} id={`${id}-photo`}>
        <Image
          key={selected.sku}
          src={`${assetDirectory}/${selected.asset}.webp`}
          alt={selected.alt}
          fill
          unoptimized={useOriginalPhoto}
          onError={useOriginalPhoto ? undefined : () => {
            setOriginalPhotos((photos) => photos.includes(selected.sku) ? photos : [...photos, selected.sku]);
          }}
          sizes="(max-width: 670px) 91vw, (max-width: 900px) 51vw, (max-width: 1650px) 54vw, 892px"
          style={{ objectPosition: selected.position }}
        />
      </div>
      <div className={styles.notes} id={`${id}-note`} aria-live="polite" aria-atomic="true">
        <p>{selected.description}</p>
        <Link href={selected.href}>View {selected.piece}<span aria-hidden="true">↗</span></Link>
      </div>
    </div>
    <noscript><style>{`.${styles.choices}{display:none}`}</style></noscript>
  </section>;
}
