import { queryOptions } from "@tanstack/react-query";
import { getPick, getPickDefaultAllocations, previewPick } from "@/lib/api";
import { queryKeys } from "@/lib/queries";

export function pickDetailQuery(id: string) {
  return queryOptions({
    queryKey: [...queryKeys.picks, "detail", id],
    queryFn: () => getPick(id),
  });
}

export function pickPreviewQuery(skuId: string, qty: number) {
  return queryOptions({
    queryKey: [...queryKeys.picks, "preview", { skuId, qty }],
    queryFn: () => previewPick({ sku_id: skuId, qty }),
  });
}

export function pickDefaultsQuery(id: string) {
  return queryOptions({
    queryKey: [...queryKeys.picks, "default-allocations", id],
    queryFn: () => getPickDefaultAllocations(id),
  });
}
