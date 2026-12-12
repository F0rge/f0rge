import { ArrowRight, ChevronUp, Catalog, ChevronRight, Download, Location, Store } from "@carbon/icons-react";
import { Button, ContentSwitcher, InlineNotification, Select, SelectItem, SkeletonText, Switch, Tag } from "@carbon/react";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { LoadingRegion } from "@/components/page-loading";
import { SkuLink } from "@/components/sku-link";
import { StaffImage } from "@/components/staff-image";
import { getHomeLowStock, getHomePerformance, skuPhotoUrl, type HomePerformance as Performance } from "@/lib/api";
import { downloadCsv } from "@/lib/csv";
import { formatQuantity } from "@/lib/quantity";
import { currentForWrite, isAccessDenied } from "@/lib/query-client";
import { Change, Metrics, Trend } from "./home-chart";
import { dateRange, figure, performanceCsv, type Metric } from "./home-performance-data";
import styles from "./home-performance.module.css";

type Branch = Performance["locations"][number];

function Categories({ categories, locations, locationId }: Pick<Performance, "categories" | "locations"> & { locationId: string }) {
  const [picked, setPicked] = useState<number | null>(null);
  const total = categories.reduce((sum, row) => sum + Number(row.sales_zar), 0);
  const selected = picked === null ? null : categories[picked];
  const shares = categories.map((row) => total ? 100 * Number(row.sales_zar) / total : 0);
  return (
    <section className={styles.panel} aria-label="Invoiced by category">
      <div className={styles.panelHead}>
        <h2 className="cds--type-heading-03">Invoiced by category</h2>
        <span className={styles.muted}>Before credits</span>
      </div>
      {total > 0 ? (
        <div className={styles.categories}>
          <div className={styles.ring}>
            <svg viewBox="0 0 180 180" aria-hidden="true">
              {shares.map((percent, i) => {
                const start = shares.slice(0, i).reduce((sum, share) => sum + share, 0);
                const arc = categories.length === 1 ? 100 : percent - Math.min(percent / 8, .55);
                return (
                  <circle key={i} cx="90" cy="90" r="77" fill="none" stroke={`var(--slice-${i})`}
                    strokeWidth={picked === i ? 27 : 23} pathLength="100" strokeDasharray={`${arc} ${100 - arc}`}
                    strokeDashoffset={-start} transform="rotate(-90 90 90)" />
                );
              })}
            </svg>
            <div aria-live="polite">
              <small>{selected?.name ?? "Invoiced"}</small>
              <strong title={figure(selected?.sales_zar ?? total, "net_sales_zar", "detail")}>
                {figure(selected?.sales_zar ?? total, "net_sales_zar")}
              </strong>
            </div>
          </div>
          <div className={styles.categoriesList}>
            {categories.map((row, i) => (
              <button key={i} type="button" aria-pressed={i === picked}
                onClick={() => setPicked(i === picked ? null : i)}
                title={`${row.name} · ${figure(row.sales_zar, "net_sales_zar", "detail")}`}>
                <span style={{ backgroundColor: `var(--slice-${i})` }} />
                <span>{row.name}</span>
                <strong>{Math.round(shares[i])}%</strong>
              </button>
            ))}
          </div>
        </div>
      ) : <p className={styles.empty}>No invoiced sales in this period.</p>}
      {selected && (
        <div className={styles.breakdown} aria-live="polite">
          <h3 className="cds--type-heading-compact-01">{selected.name} by location</h3>
          <dl>
            {locations.filter((l) => !locationId || l.location_id === locationId).map((branch) => {
              const amount = selected.locations.find((l) => l.location_id === branch.location_id)?.sales_zar ?? 0;
              return <div key={branch.location_id ?? "unassigned"}>
                <dt>{branch.name}</dt>
                <dd>{figure(amount, "net_sales_zar", "detail")}</dd>
              </div>;
            })}
          </dl>
        </div>
      )}
    </section>
  );
}

function Locations({ locations, selected, onSelect }: {
  locations: Branch[]; selected: string; onSelect: (branch?: Branch) => void;
}) {
  const total = locations.reduce((sum, row) => sum + Math.max(0, Number(row.net_sales_zar)), 0);
  const unassigned = locations.some((row) => row.location_id === null);
  return (
    <section className={styles.panel} aria-label="Order and layby locations">
      <div className={styles.panelHead}>
        <h2 className="cds--type-heading-03">Order and layby locations</h2>
        {selected && <Button kind="ghost" size="sm" onClick={() => onSelect()}>Show all</Button>}
      </div>
      <div className={styles.locations}>
        {locations.map((row) => {
          const active = selected === row.location_id;
          const amount = Number(row.net_sales_zar);
          const content = <>
            <span className={styles.storeLine}>
              <Store size={18} />
              <strong>{row.name}</strong>
              <span className={styles.muted}>{row.orders} {row.orders === 1 ? "invoice" : "invoices"}</span>
              <strong title={figure(row.net_sales_zar, "net_sales_zar", "detail")}>{figure(row.net_sales_zar, "net_sales_zar")}</strong>
              <Change current={row.net_sales_zar} previous={row.previous_net_sales_zar} />
            </span>
            <span className={styles.bar}>
              <span style={{ width: total && amount > 0 ? `${amount * 100 / total}%` : "0%" }} />
            </span>
          </>;
          return row.location_id
            ? <button type="button" className={styles.store} key={row.location_id} aria-pressed={active}
                onClick={() => onSelect(active ? undefined : row)}>{content}</button>
            : <div className={styles.store} key="unassigned">{content}</div>;
        })}
        {!locations.length && <p className={styles.empty}>No locations to compare.</p>}
      </div>
      {unassigned && <p className={styles.footnote}>Sales without a linked location, including direct till sales and manual invoices, count only in All locations.</p>}
    </section>
  );
}

const stockPageSize = 10;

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
  const count = result?.low_stock_count ?? data.low_stock_count;
  const context = { key: "home-low-stock", label: "Low stock", ids: rows.map((item) => item.sku_id) };
  return (
    <section className={styles.panel} aria-label="Low stock">
      <div className={styles.panelHead}>
        <h2 className="cds--type-heading-03">Low stock <Tag size="sm" type="gray">{count}</Tag></h2>
        {(expanded || data.low_stock_count > data.low_stock.length) && (
          <Button kind="ghost" size="sm" renderIcon={expanded ? ChevronUp : ArrowRight} aria-expanded={expanded}
            onClick={() => setOffset(expanded ? null : 0)}>
            {expanded ? "Show fewer" : "Review stock"}
          </Button>
        )}
      </div>
      {expanded && query.isPending && <LoadingRegion label="Loading low stock…"><SkeletonText paragraph lineCount={3} /></LoadingRegion>}
      {expanded && query.isError && <div className={styles.error}>
        <InlineNotification kind="error" title="Couldn’t load low stock." lowContrast hideCloseButton />
        {!isAccessDenied(query.error) && <Button kind="tertiary" size="sm" onClick={() => void query.refetch()}>Try again</Button>}
      </div>}
      {rows.map((item) => (
        <SkuLink key={item.sku_id} id={item.sku_id} context={context} className={styles.product}>
          <span className={styles.image}>
            <Catalog size={20} aria-hidden="true" />
            <StaffImage alt="" width={36} height={36} src={skuPhotoUrl({ id: item.sku_id, photo_version: item.photo_version }, "thumb")} />
          </span>
          <strong title={`${item.name} · ${item.our_ref}`}>{item.name}</strong>
          <span className={styles.muted}>{item.location_name ?? "Multiple locations"}</span>
          <Tag type={Number(item.on_hand) === 1 ? "red" : "warm-gray"} size="sm">{formatQuantity(Number(item.on_hand))} left</Tag>
          <ChevronRight size={16} aria-hidden="true" />
        </SkuLink>
      ))}
      {result && !rows.length && <p className={styles.empty}>
        {offset ? "No more low-stock products." : "No products with only one or two units left."}
      </p>}
      {expanded && (offset > 0 || count > stockPageSize) && (
        <div className={styles.paging}>
          <Button kind="ghost" size="sm" disabled={offset === 0 || query.isFetching}
            onClick={() => setOffset(offset - stockPageSize)}>Previous</Button>
          <span aria-live="polite">{rows.length > 0 && `${offset + 1}–${offset + rows.length} of ${count}`}</span>
          <Button kind="ghost" size="sm" disabled={offset + stockPageSize >= count || query.isFetching || query.isError}
            onClick={() => setOffset(offset + stockPageSize)}>Next</Button>
        </div>
      )}
    </section>
  );
}

export function HomePerformance({ canViewCost }: { canViewCost: boolean }) {
  const [days, setDays] = useState<7 | 30>(7);
  const [location, setLocation] = useState<Branch>();
  const [metric, setMetric] = useState<Metric>("net_sales_zar");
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
  const selectedMetric = metric === "gross_margin_percent" && !margin ? "net_sales_zar" : metric;
  const options = data?.locations ?? (location && !denied ? [location] : []);

  function exportReport() {
    if (!data || !currentForWrite(query)) return;
    const { headers, rows } = performanceCsv(data, locationId, margin);
    downloadCsv(`firstout-sales-${days}-days.csv`, headers, rows);
  }

  return (
    <section className={styles.dashboard} aria-labelledby="home-overview">
      <header className={styles.header}>
        <div>
          <h1 className="cds--type-heading-05" id="home-overview">Business overview</h1>
          <p aria-live="polite" className="cds--type-body-01">
            {data ? dateRange(data.current, true) : `Last ${days} complete days`} · Compared with the previous {days} days
          </p>
          {locationId && <p className="cds--type-body-01">
            Only linked orders and laybys. Online orders use their fulfilment location.
          </p>}
        </div>
        <div className={styles.controls}>
          <div className={styles.location}>
            <Location size={18} aria-hidden="true" />
            <Select id="home-location" labelText="Location" hideLabel value={locationId}
              disabled={!options.length} onChange={(e) => setLocation(options.find((row) => row.location_id === e.target.value))}>
              <SelectItem value="" text="All locations" />
              {options.map((row) => row.location_id && <SelectItem key={row.location_id} value={row.location_id} text={row.name} />)}
            </Select>
          </div>
          <ContentSwitcher aria-label="Reporting period" selectedIndex={days === 7 ? 0 : 1}
            onChange={({ index }) => setDays(index === 1 ? 30 : 7)}>
            <Switch text="7 days" /><Switch text="30 days" />
          </ContentSwitcher>
          <Button kind="tertiary" size="md" renderIcon={Download} disabled={!data || !currentForWrite(query)}
            onClick={exportReport} aria-label="Export daily figures as CSV">
            <span>Export</span>
          </Button>
        </div>
      </header>
      {query.isError && <div className={styles.error}>
        <InlineNotification kind="error" title="Business overview" lowContrast hideCloseButton
          subtitle={denied ? "You don’t have access to sales reports." :
            data ? "Couldn’t refresh sales. Showing the last available figures." : "Couldn’t load the sales figures."} />
        {!denied && <Button kind="tertiary" onClick={() => void query.refetch()}>Try again</Button>}
      </div>}
      {query.isPending && <LoadingRegion label="Loading sales…">
        <div className={styles.panel}><SkeletonText heading width="44%" /><SkeletonText paragraph lineCount={4} /></div>
      </LoadingRegion>}
      {data && <>
        <Metrics data={data} metric={selectedMetric} margin={margin} onChange={setMetric} />
        <div className={styles.charts}>
          <Trend data={data} metric={selectedMetric} />
          <Categories categories={data.categories} locations={data.locations} locationId={locationId} key={`${days}-${locationId}`} />
        </div>
        <div className={styles.reports}>
          <Locations locations={data.locations} selected={locationId} onSelect={setLocation} />
          <LowStock key={locationId} data={data} locationId={locationId} />
        </div>
        <p className={styles.notes}>Sales exclude VAT. Net sales deduct credits issued in the period. Stock levels are current.</p>
      </>}
    </section>
  );
}
