import { useEffect, useId, useRef, useState } from "react";
import { Blend, Check, ChevronDown, Layers, Ruler } from "lucide-react";
import { Button } from "@f0rge/ui";
import type { CardOptionGroup } from "@/lib/card-options";
import styles from "./product-card.module.css";

const icons = { colour: Blend, fabric: Layers, finish: Layers, material: Layers, size: Ruler };
const plurals = { colour: "colours", fabric: "fabrics", finish: "finishes", material: "materials", size: "sizes" };

export function CardOptionPicker({ title, groups, onChoose }: {
  title: string;
  groups: CardOptionGroup[];
  onChoose: (variantId: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const picker = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const panelId = useId();
  const Icon = icons[groups[0].kind];
  const repeatedKind = (group: CardOptionGroup) => groups.some((other) => other.id !== group.id && other.kind === group.kind);
  const counts = groups.map((group) => repeatedKind(group) ? `${group.title} (${group.choices.length})`
    : `${group.choices.length} ${plurals[group.kind]}`).join(", ");

  useEffect(() => {
    if (!open) return;
    function outside(event: MouseEvent) {
      if (event.target instanceof Node && !picker.current?.contains(event.target)) setOpen(false);
    }
    document.addEventListener("click", outside, true);
    return () => document.removeEventListener("click", outside, true);
  }, [open]);

  function closeAndFocus() {
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  }

  return <div ref={picker} className={styles.picker}
    onBlur={(event) => {
      // A pointer press can clear focus without focusing the option before its click.
      if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) setOpen(false);
    }}
    onKeyDown={(event) => {
      if (open && event.key === "Escape") {
        event.preventDefault();
        closeAndFocus();
      }
    }}>
    <Button ref={trigger} type="button" variant="outline" className={styles.badge} aria-label={`${counts} for ${title}`}
      aria-controls={panelId} aria-expanded={open} onClick={() => setOpen(!open)}>
      <Icon aria-hidden className="size-4" /><span>{counts}</span><ChevronDown aria-hidden className={`size-3 ${styles.chevron}`} />
    </Button>
    <div id={panelId} className={styles.panel} inert={!open}>
      {groups.map((group) => <div key={group.id} role="group" aria-label={`Choose ${repeatedKind(group) ? group.title.toLowerCase() : group.kind}`}>
        {groups.length > 1 && <div className={styles.axis}>{group.title}</div>}
        {group.choices.map((choice) => <Button key={choice.id} type="button" variant="ghost" className={styles.option}
          aria-pressed={choice.selected} onClick={() => { onChoose(choice.variantId); closeAndFocus(); }}>
          {(choice.swatchImage || choice.swatch) && <span aria-hidden className={styles.sample} data-kind={group.kind}
            style={{ backgroundColor: choice.swatch, backgroundImage: choice.swatchImage ? `url("${choice.swatchImage}")` : undefined }} />}
          <span>{choice.label}</span>{choice.selected && <Check aria-hidden className="ml-auto size-3.5" />}
        </Button>)}
      </div>)}
    </div>
  </div>;
}
