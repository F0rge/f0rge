import type { MedusaVariant } from "@/lib/medusa";
import { variantChoices } from "@/lib/product-variants";
import { variantHref } from "@/lib/shop-filters";

export function VariantLinks({ path, variants }: { path: string; variants: MedusaVariant[] }) {
  if (variants.length < 2) return null;
  return <details className="text-sm">
    <summary className="w-fit cursor-pointer py-2 text-muted-foreground focus-visible:outline-2">View all SKUs</summary>
    <ul className="mt-1 space-y-1">
      {variants.map((variant, index) => {
        const choice = Object.values(variantChoices(variant)).join(" / ");
        const label = [choice, variant.sku && `SKU ${variant.sku}`].filter(Boolean).join(" · ");
        return <li key={variant.id}>
          <a href={variantHref(path, variant.id)}
            className="inline-block py-1 underline underline-offset-4">{label || variant.title || `Option ${index + 1}`}</a>
        </li>;
      })}
    </ul>
  </details>;
}
