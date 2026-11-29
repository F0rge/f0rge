"use client";

import { Button, cn } from "@f0rge/ui";
import { Check } from "lucide-react";
import Image from "next/image";
import { useId, useState, type KeyboardEvent } from "react";
import type { MedusaVariant, StoreProduct } from "@/lib/medusa";
import { materialSample, type MaterialSample } from "@/lib/material-samples";
import { pickVariant, productVariantOptions, variantChoices } from "@/lib/product-variants";
import styles from "./variant-selector.module.css";

type SelectVariant = (optionId: string, index: number, variant: MedusaVariant) => void;
type Choice = { value: string; label: string; index: number; variant: MedusaVariant; sample?: MaterialSample; hex?: string | null };

const colourAxis = /\bcolou?r\b/i;
const finishAxis = /\bfinish\b/i;

function sharedText(values: (string | undefined)[]): string | undefined {
  return values.every((value) => value === values[0]) ? values[0] : undefined;
}

function selectAtBoundary(event: KeyboardEvent<HTMLInputElement>) {
  if (event.key !== "Home" && event.key !== "End") return;
  const input = event.currentTarget;
  const radios = input.ownerDocument.getElementsByName(input.name);
  const target = event.key === "Home" ? radios[0] : radios[radios.length - 1];
  if (target instanceof HTMLInputElement) {
    event.preventDefault();
    target.focus();
    target.click();
  }
}

function SwatchImage({ sample }: { sample: MaterialSample }) {
  const [failed, setFailed] = useState(false);
  if (failed) return null;
  return <Image unoptimized loading="eager" src={sample.swatch} alt="" width={sample.swatchSize} height={sample.swatchSize}
    className={styles.thumb} style={{ maxWidth: sample.swatchSize, maxHeight: sample.swatchSize }}
    ref={(img) => { if (img?.complete && img.naturalWidth === 0) setFailed(true); }}
    onError={() => setFailed(true)} />;
}

function OptionGroup({ id, title, choices, selected, onSelect }: {
  id: string; title: string; choices: Choice[]; selected?: string; onSelect: SelectVariant;
}) {
  const groupId = useId();
  const legend = sharedText(choices.map(({ sample }) => sample?.groupTitle)) ?? title;
  const note = sharedText(choices.map(({ sample }) => sample?.optionNote));
  const visual = choices.some(({ sample, hex }) => sample || hex);
  const round = colourAxis.test(legend) || finishAxis.test(legend) || choices.every(({ sample }) => sample?.kind === "colour");

  function label(item: Choice) {
    if (!item.sample) return item.label;
    // If the note does not apply to every option, show it only on the finishes it describes.
    return item.sample.optionNote && !note ? `${item.sample.label} · ${item.sample.optionNote}` : item.sample.label;
  }
  function select(item: Choice) { onSelect(id, item.index, item.variant); }

  return <fieldset className="min-w-0" data-variant-option={title}>
    <legend className="text-sm font-medium">{legend}</legend>
    {visual ? <div className={cn(styles.choices, round && styles.rounds)}>
      {choices.map((item) => <label key={item.value} className={styles.choice}>
        <input className={styles.radio} type="radio" name={groupId} value={item.value} checked={item.value === selected}
          aria-label={label(item)} onChange={() => select(item)} onKeyDown={selectAtBoundary} />
        {item.sample ? <SwatchImage key={item.sample.swatch} sample={item.sample} />
          : item.hex && <span aria-hidden="true" className={styles.thumb} style={{ backgroundColor: item.hex }} />}
        <span className={styles.name}>{label(item)}</span>
        <Check aria-hidden="true" className={styles.check} />
      </label>)}
    </div> : <div className="mt-2 flex flex-wrap gap-2">
      {choices.map((item) => <Button key={item.value} type="button" variant={selected === item.value ? "default" : "outline"}
        aria-pressed={selected === item.value} className="h-auto min-h-11 max-w-full whitespace-normal text-start" onClick={() => select(item)}>
        {label(item)}
      </Button>)}
    </div>}

    {note && <p className={styles.note}>{note}</p>}
  </fieldset>;
}

export function VariantSelector({ product, active, onSelect }: {
  product: StoreProduct; active?: MedusaVariant; onSelect: SelectVariant;
}) {
  const options = productVariantOptions(product, "source");
  if (!options.length) return null;
  const selected = variantChoices(active, "source");
  // swatch_hex describes the SKU. Attribute it to an axis only when its meaning is unambiguous.
  const colourOptions = options.filter(({ title }) => colourAxis.test(title) || finishAxis.test(title));
  return <div className="space-y-4 border-t pt-6">{options.map(({ id, title, availableValues }) => {
    const choices = availableValues.flatMap((value, index): Choice[] => {
      const variant = selected[id] === value ? active : pickVariant(product.variants, active, id, value);
      if (!variant) return [];
      const sample = materialSample(variant.sku, title, value);
      const hex = colourOptions.length === 1 && colourOptions[0].id === id ? variant.metadata?.swatch_hex : null;
      return [{ value, label: variantChoices(variant)[id] ?? value, index, variant, sample, hex }];
    });
    return <OptionGroup key={id} id={id} title={title} choices={choices} selected={selected[id]} onSelect={onSelect} />;
  })}</div>;
}
