import type { HomePerformance } from "@/lib/api";
import { stockPageSize } from "@/app/home-performance-view";
import { locations } from "./demo-data";

const storeIds = [1, 2] as const;
export type DemoBranch = 0 | (typeof storeIds)[number];

export function demoBranch(locationId?: string | null): DemoBranch {
  return storeIds.find((id) => String(id) === locationId) ?? 0;
}

// Two consecutive 30-day periods ending 10 December 2026. Amounts are whole rand.
type Sales = [net: number, invoices: number, grossProfit: number];
const ledger: [sandton: Sales, rosebank: Sales][] = [
  [[13850, 8, 4571], [11350, 6, 4051]],
  [[13400, 8, 4847], [7600, 4, 2696]],
  [[15750, 11, 5484], [14150, 8, 4493]],
  [[9300, 7, 2888], [10700, 7, 3222]],
  [[8350, 6, 2548], [5750, 4, 1902]],
  [[10600, 7, 3616], [6500, 4, 2368]],
  [[6800, 4, 2496], [7200, 4, 2547]],
  [[15250, 9, 5279], [15650, 8, 4945]],
  [[14400, 10, 4468], [8600, 5, 2643]],
  [[16250, 12, 5091], [11550, 7, 3949]],
  [[7400, 6, 2604], [8600, 6, 3184]],
  [[7400, 5, 2745], [6400, 4, 2253]],
  [[13400, 8, 4605], [7600, 5, 2396]],
  [[10900, 6, 3393], [9300, 5, 2930]],
  [[15850, 10, 5112], [18450, 10, 6511]],
  [[12600, 9, 4563], [9100, 5, 3409]],
  [[15200, 12, 5674], [9000, 6, 3147]],
  [[6950, 5, 2370], [7050, 5, 2226]],
  [[8150, 5, 2557], [8750, 6, 2834]],
  [[16450, 9, 5473], [10150, 6, 3688]],
  [[14850, 9, 5515], [10050, 5, 3795]],
  [[16100, 12, 6027], [18300, 11, 6351]],
  [[9450, 7, 3198], [8650, 6, 2748]],
  [[13750, 10, 4367], [7850, 6, 2620]],
  [[8400, 5, 2886], [6800, 5, 2536]],
  [[10400, 6, 3947], [12200, 7, 4625]],
  [[18100, 11, 6771], [13700, 7, 4719]],
  [[16800, 12, 5652], [9700, 5, 3113]],
  [[16000, 12, 5168], [15500, 10, 5338]],
  [[6900, 5, 2447], [7600, 5, 2900]],
  [[13350, 9, 5158], [8550, 6, 3243]],
  [[11900, 7, 4437], [7700, 5, 2635]],
  [[13650, 8, 4575], [15150, 8, 4935]],
  [[17550, 11, 5788], [16850, 9, 5989]],
  [[15750, 12, 5762], [9050, 6, 3520]],
  [[15600, 12, 6111], [12000, 8, 4541]],
  [[6100, 4, 2262], [7200, 5, 2452]],
  [[14200, 8, 4756], [11400, 7, 3785]],
  [[16200, 9, 5475], [9200, 5, 3373]],
  [[17200, 11, 6478], [15900, 9, 6278]],
  [[15650, 11, 6191], [17750, 10, 6686]],
  [[12750, 10, 4695], [8550, 6, 2906]],
  [[15600, 11, 5241], [9700, 7, 3295]],
  [[7450, 4, 2587], [8050, 5, 3039]],
  [[15700, 9, 6073], [15800, 9, 6309]],
  [[18950, 11, 7541], [11150, 6, 4173]],
  [[12800, 9, 4680], [9300, 5, 3166]],
  [[12400, 10, 4196], [14500, 10, 5054]],
  [[10400, 8, 3717], [8800, 6, 3415]],
  [[20950, 13, 8298], [11850, 8, 4767]],
  [[14600, 8, 5825], [12800, 8, 4757]],
  [[17850, 10, 6481], [20650, 11, 7068]],
  [[20150, 14, 6896], [14150, 8, 5072]],
  [[22150, 17, 8156], [13250, 8, 5269]],
  [[14850, 11, 6002], [15350, 11, 6198]],
  [[19600, 13, 7815], [20600, 14, 7602]],
  [[16750, 10, 6048], [10150, 6, 3508]],
  [[24900, 14, 8656], [17200, 9, 6348]],
  [[22650, 15, 8592], [26050, 14, 10583]],
  [[29800, 22, 12248], [26500, 16, 10705]],
];

function sum(rows: Sales[]): Sales {
  return rows.reduce(([net, count, gross], [n, c, g]) => [net + n, count + c, gross + g], [0, 0, 0]);
}

const history = ledger.map(([sandton, rosebank], index) => ({
  date: new Date(Date.UTC(2026, 9, 12 + index)).toISOString().slice(0, 10),
  sales: [sum([sandton, rosebank]), sandton, rosebank],
}));

function metrics([net, orders, gross]: Sales) {
  return {
    net_sales_zar: net.toFixed(2),
    orders,
    average_order_zar: (net / orders).toFixed(2),
    gross_margin_percent: (100 * gross / net).toFixed(2),
  };
}

function salesForBranch(rows: typeof history, branch: DemoBranch) {
  return sum(rows.map((day) => day.sales[branch]));
}

function period(rows: typeof history, branch: DemoBranch) {
  return {
    totals: metrics(salesForBranch(rows, branch)),
    daily: rows.map(({ date, sales }) => ({ date, ...metrics(sales[branch]) })),
  };
}

// The first three also appear in the Low stock report example.
const stock = [
  ["LIN–03", "Linen cushion", 1, 2],
  ["OTT–01", "Cove ottoman", 2, 2],
  ["HOK–01", "Brass hook", 1, 1],
  ["RUG–01", "Woven rug", 2, 1],
  ["ASH–01", "Ash side table", 1, 2],
  ["MIR–01", "Oak mirror", 2, 1],
  ["THR–01", "Cotton throw", 1, 2],
  ["BEN–01", "Oak bench", 2, 2],
  ["BAS–01", "Reed basket", 1, 1],
  ["PEN–01", "Glass pendant", 2, 2],
  ["STL–01", "Elm stool", 1, 2],
  ["TRA–01", "Marble tray", 2, 1],
  ["BOW–01", "Ceramic bowl", 2, 2],
  ["DES–01", "Oak desk", 2, 2],
  ["SHE–01", "Wall shelf", 2, 1],
  ["PLA–01", "Clay planter", 2, 2],
  ["SHA–01", "Rattan shade", 2, 1],
  ["RUN–01", "Linen runner", 2, 2],
] as const;

export function demoLowStock(branch: DemoBranch): HomePerformance["low_stock"] {
  return stock
    .filter(([, , id]) => !branch || branch === id)
    .map(([our_ref, name, id, on_hand]) => ({
      sku_id: our_ref, our_ref, name, on_hand, location_name: locations[id], photo_version: null,
    }));
}

export function demoPerformance(days: 7 | 30, branch: DemoBranch): HomePerformance {
  const current = history.slice(-days);
  const previous = history.slice(-2 * days, -days);
  const shares = days === 7 ? [[49, 22, 17], [39, 31, 16]] : [[45, 24, 16], [41, 28, 21]];
  const branches = storeIds.map((id, i) => {
    const [net, orders] = salesForBranch(current, id);
    const [prior] = salesForBranch(previous, id);
    // Textiles gets the remainder so rounding never changes the branch total.
    const amounts = shares[i].map((rate) => Math.round(net * rate / 100));
    amounts.push(net - amounts.reduce((a, b) => a + b, 0));
    return {
      amounts,
      location: {
        location_id: String(id), name: locations[id], orders,
        net_sales_zar: net.toFixed(2), previous_net_sales_zar: prior.toFixed(2),
      },
    };
  });

  const selected = branches.filter(({ location }) => !branch || location.location_id === String(branch));
  const stockRows = demoLowStock(branch);
  return {
    current: period(current, branch),
    previous: period(previous, branch),
    locations: branches.map(({ location }) => location),
    categories: ["Furniture", "Lighting", "Homeware", "Textiles"].map((name, i) => ({
      name,
      sales_zar: selected.reduce((total, row) => total + row.amounts[i], 0).toFixed(2),
      locations: selected.map(({ location, amounts }) => ({
        location_id: location.location_id, sales_zar: amounts[i].toFixed(2),
      })),
    })),
    low_stock_count: stockRows.length,
    low_stock: stockRows.slice(0, stockPageSize),
    can_view_margin: true,
  };
}
