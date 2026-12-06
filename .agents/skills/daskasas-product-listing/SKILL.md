---
name: daskasas-product-listing
description: Prepare supplier products and SKU variants for the DasKasas storefront, from email or photo transfer through Firstout reconciliation, photography, listing review, and approved publication.
---

# Prepare a DasKasas product listing

## Reconcile the supplier batch

Use the specified supplier email, transfer or attachments. Match each source photo to an exact SKU and variant, keeping the originals. Include every SKU mentioned in the email or transfer, including items with missing photos or conflicting references. If the transfer needs the operator to act, continue with the available supplier material and record what's missing.

Check Firstout and the live storefront by SKU and variant. Record the Firstout match, stock on hand, sellable quantity, incoming quantity and ETA when available, price, listing URL and publication status. Distinguish a verified zero from an unknown quantity. Surface ambiguous identities and missing prerequisites before staging those SKUs. For catalogue and release details, use [the storefront reference](references/storefront.md).

## Prepare the listing

Compare products in the same live category. Use the same naming and grouping conventions, including concise model and product-type titles. Give fabric and colour customer-facing variant labels grounded in the supplier material, swatches and Firstout data. Keep dimensions in **Dimensions & fit**. Use measured dimensions and match each diagram to the exact selected variant photo. For modular products, show verified component measurements when the assembled footprint is unavailable.

## Produce and refine the gallery

Use Imagen and the source photos to build the complete gallery for each variant. Derive the shot list and order from comparable live listings. For example, the sofa batch used front, angled, rear, room setting, upholstery detail and construction detail. Keep identifying features, proportions, material, colour and configuration consistent across the set.

Use featured DasKasas listings to benchmark setting shots. For every other product used to style the room, match the depicted design and finish to a stocked DasKasas SKU. This applies to tables, rugs and other merchandise. Style the room with enough texture and detail to feel lived in while keeping the main product clear.

For each setting shot, compare it with the SKU's source photos and the featured-product references. Critique product fidelity, composition, scale, lighting, material rendering and prop accuracy to a Jony Ive standard of precision and finish. Revise the specific flaws, then compare the revision again. Repeat this critique–revise–review loop until the shot meets that standard and sits comfortably alongside the featured gallery. Recheck all depicted products after each revision. If a missing source or tool limitation prevents the shot from meeting the bar, mark it as needing revision and name the blocker in the review. Apply the same review loop to any other gallery shot that falls short.

## Present the review

Create an HTML table with one row per supplier SKU. Include the proposed product and variant names, every available supplier and proposed gallery photo, verified dimensions or a diagram preview, on-hand and incoming quantities, Firstout match, live-site status and link, and readiness with the remaining blocker or decision. Make the photos easy to inspect and clearly label their role. Reflect the user's feedback in the selected assets and readiness. Before publication, confirm the exact SKUs, gallery assets, naming and availability behavior with the user.

## Publish and verify the approved batch

Apply approved titles in Firstout as part of the current catalogue workflow. For an existing listing or a reimport, follow the [source title and identity checks](references/storefront.md#persist-titles-in-firstout). For an approved out-of-stock listing, use the site's existing email availability alert. When dimension calibration or other code is needed, follow the repository's normal PR and release process.

After the source sync and any release, reopen each approved live variant. Verify the title, option labels, gallery order and photos, dimension guides, price, and availability or alert. Verify changed titles and preserved identities through the [post-sync checks](references/storefront.md#verify-titles-through-normal-sync). Report the product links and observed results by SKU, including any item still waiting for assets, approval, sync or deployment.
