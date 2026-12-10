# Firstout and DasKasas publication

## Identify the product and its source

Match each supplier reference to the exact Firstout SKU and `our_ref`. Record the current selection, group ID, membership and options, live product and variant IDs, and availability before editing an existing listing.

## Persist titles in Firstout

Use the approved shopper-facing title when first creating a Firstout group or standalone SKU. The [Ops Commerce catalogue](../../../../apps/firstout/backend/app/services/ops_commerce.py) supplies the group title for a grouped product and the SKU name for a standalone product. The [merchandising sync](../../../../apps/storefront/commerce/src/sync-firstout.ts) can restore the reviewed Firstout title after a Medusa-only edit.

For a rename, use a supported source-side operation on the existing Firstout record. Rename a grouped product on its existing group ID, keeping its SKU membership and options. Rename a standalone product by its exact SKU ID and `our_ref`. The [curated catalogue importer](../../../../apps/firstout/backend/app/services/curated_catalogue.py) derives group IDs from the title. A reimport can therefore create a different group, product and variants for a title change. Check the planned import against the recorded IDs and membership. If the available operation or access cannot preserve identity, surface the blocker before applying it.

## Verify titles through normal sync

Read back the effective title for each SKU in the Firstout feed. Once a normal catalogue sync completes, open each affected public product URL with its exact variant selected. Compare its title, product ID, variant IDs and stock alert availability with the expected title and recorded listing details. Repeat after a subsequent normal sync to catch a delayed overwrite. Report a rename as durable when the approved title persists through these checks.

## Choose and preview the import

Use the approved scope in Firstout's [DasKasas catalogue import](../../../../apps/firstout/frontend/src/app/catalogue/curated/page.tsx). Consult the [manifest schema](../../../../apps/firstout/backend/app/schemas/curated_catalogue.py) and [archive validator](../../../../apps/firstout/backend/app/services/curated_catalogue_archive.py) for the current format and limits.

- **Entire catalogue** replaces the selection. Carry forward unaffected selected SKUs and existing group members as identity-only rows unless an approved change calls for regrouping. Full-scope gallery edits can unlink an existing group even when the archive omits groups. Reconcile the proposed diff against the current selection before apply.
- **Single SKU** updates the details and three studio photos for a selected SKU. **Setting and detail photos** updates those image roles without replacing the selection.
- Preview the exact archive and verify that the counts, IDs, held SKUs and group effects match the approved plan. Apply through the supported Firstout operation and retain the result. Live verification follows synchronization.

For a curated product with no currently purchasable variant, the [commerce sync](../../../../apps/storefront/commerce/src/sync-firstout.ts) requires a complete reviewed gallery on every variant before listing it for email alerts. It includes three studio views, a setting and two details, all distinct. Keep zero availability and verify the existing **Email me when available** control on the exact variant. Stock alerts bind to variant IDs, so preserve those IDs on existing listings and check the control without creating a live subscription.

## Build and verify Dimensions & fit

Read [product dimensions](../../../../apps/storefront/web/src/lib/product-dimensions.ts) for the accepted data and [fit photos](../../../../apps/storefront/web/src/lib/fit-photos.ts) for calibrations. Use the exact image URL served in the variant's [selected gallery](../../../../apps/storefront/web/src/lib/product-variants.ts), its actual pixel dimensions, and bounds around the furniture excluding its shadow. For an isolated component, match its calibration key to the published measurement label and position the guides around it in a suitable crop. Leave the measurements as verified text where the image cannot support an accurate diagram. A replaced image requires fresh calibration even at the same gallery position.

If the guide needs code, follow the [normal F0rge review and release process](../../../../docs/agents/github-publisher.md). After the release and a catalogue sync, verify the guide or measurement fallback on the exact variant.
