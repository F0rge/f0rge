/**
 * The order the purchase orders pane shows. `pageIds` is the table's current page, undefined until
 * it first settles (`[]` when it is empty or failed to load).
 * - Not settled yet: `?record=` if the URL names one, else undefined (the pane's skeleton).
 * - `?record=` on the page: that order.
 * - Otherwise the page's first order, so a filter that hides the chosen order never leaves its
 *   pane on screen; null when the page has none (the "Select a purchase order" prompt).
 */
export function selectedOrderId(
  pageIds: readonly string[] | undefined,
  record: string | null,
): string | null | undefined {
  if (pageIds === undefined) return record ?? undefined;
  return record && pageIds.includes(record) ? record : (pageIds[0] ?? null);
}
