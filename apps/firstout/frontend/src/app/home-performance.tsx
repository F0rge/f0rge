import { Catalog, ChevronRight } from "@carbon/icons-react";
import { Button, InlineNotification, SkeletonText } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { LoadingRegion } from "@/components/page-loading";
import { SkuLink } from "@/components/sku-link";
import { StaffImage } from "@/components/staff-image";
import { getHomeLowStock, getHomePerformance, skuPhotoUrl, type HomePerformance as Performance } from "@/lib/api";
import { currentForWrite, isAccessDenied } from "@/lib/query-client";
import { PerformanceView, StockList, StockProduct } from "./home-performance-view";
import styles from "./home-performance.module.css";

type Branch = Performance["locations"][number];

function LowStock({ data, locationId }: { data: Performance; locationId: string }) {
  const [offset, setOffset] = useState<number | null>(null);
  const expanded = offset !== null;
  const query = useQuery({
    // Keep the list under the report key so a denial clears both views.
    queryKey: ["home-performance", "low-stock", locationId, offset],
    enabled: expanded,
    gcTime: 0,
    queryFn: ({ signal }) => getHomeLowStock(locationId, offset ?? 0, signal),
  });
  const result = expanded ? query.data : data;
  const rows = result?.low_stock ?? [];
  const context = { key: "home-low-stock", label: "Low stock", ids: rows.map((item) => item.sku_id) };
  return (
    <StockList data={data} result={result} offset={offset} setOffset={setOffset}
      busy={query.isFetching} failed={query.isError} renderItem={(item) => (
        <SkuLink key={item.sku_id} id={item.sku_id} context={context} className={styles.product}>
          <StockProduct item={item} image={<>
            <Catalog size={20} aria-hidden="true" />
            <StaffImage alt="" width={36} height={36} src={skuPhotoUrl({ id: item.sku_id, photo_version: item.photo_version }, "thumb")} />
          </>} />
          <ChevronRight size={16} aria-hidden="true" />
        </SkuLink>
      )}>
      {expanded && query.isPending && <LoadingRegion label="Loading low stock…"><SkeletonText paragraph lineCount={3} /></LoadingRegion>}
      {expanded && query.isError && <div className={styles.error}>
        <InlineNotification kind="error" title="Couldn’t load low stock." lowContrast hideCloseButton />
        {!isAccessDenied(query.error) && <Button kind="tertiary" size="sm" onClick={() => void query.refetch()}>Try again</Button>}
      </div>}
    </StockList>
  );
}

export function HomePerformance({ canViewCost }: { canViewCost: boolean }) {
  const [days, setDays] = useState<7 | 30>(7);
  const [location, setLocation] = useState<Branch>();
  const locationId = location?.location_id ?? "";
  const query = useQuery({
    // The response can include cost information. Discard inactive location/period copies.
    gcTime: 0,
    queryKey: ["home-performance", days, locationId, canViewCost],
    queryFn: ({ signal }) => getHomePerformance(days, locationId, signal),
  });
  const denied = isAccessDenied(query.error);
  const data = denied ? undefined : query.data;
  // A refresh may still succeed after cost access alone has been revoked.
  const margin = canViewCost && Boolean(data?.can_view_margin) && currentForWrite(query);
  const options = data?.locations ?? (location && !denied ? [location] : []);

  return (
    <PerformanceView data={data} days={days} setDays={setDays} locationId={locationId}
      setLocation={setLocation} options={options} margin={margin} canExport={currentForWrite(query)}
      status={<>
        {query.isError && <div className={styles.error}>
          <InlineNotification kind="error" title="Business overview" lowContrast hideCloseButton
            subtitle={denied ? "You don’t have access to sales reports." :
              data ? "Couldn’t refresh sales. Showing the last available figures." : "Couldn’t load the sales figures."} />
          {!denied && <Button kind="tertiary" onClick={() => void query.refetch()}>Try again</Button>}
        </div>}
        {query.isPending && <LoadingRegion label="Loading sales…">
          <div className={styles.panel}><SkeletonText heading width="44%" /><SkeletonText paragraph lineCount={4} /></div>
        </LoadingRegion>}
      </>}>
      {data && <LowStock key={locationId} data={data} locationId={locationId} />}
    </PerformanceView>
  );
}
