import type { ReactNode, CSSProperties } from "react";
import { Button, Tag } from "@carbon/react";
import {
  Catalog,
  Document,
  ShoppingBag,
  Location,
  DataTable,
  ArrowsHorizontal,
  DeliveryTruck,
  Money,
  Receipt,
  Calendar,
  Renew,
  Finance,
  Locked,
  ChartBar,
  ArrowRight,
  Subtract,
  Add,
} from "@carbon/icons-react";
import { chairFinishes, chairPrices, money, sectionPath, type Samples, type Feature } from "./content";
import { Chair, chairColours } from "./illustrations";

type DemoProps = { feature: Feature; samples: Samples; choose: (n: number) => void; viewBins: () => void };
const headings = {
  catalogue: ["Product details", Catalog],
  prices: ["Quote", Document],
  reorder: ["Reorder list", ShoppingBag],
  purchase: ["Purchase order", ShoppingBag],
  bins: ["On hand by bin", Location],
  stocktake: ["Stocktake", DataTable],
  transfer: ["Branch transfer", ArrowsHorizontal],
  delivery: ["Delivery run", DeliveryTruck],
  till: ["Current sale", Money],
  quote: ["Quote", Receipt],
  layby: ["Layby", Calendar],
  returns: ["Return", Renew],
  match: ["Unmatched queue", Finance],
  schedule: ["Repeating invoice", Calendar],
  period: ["Accounting periods", Locked],
  reports: ["Stock & sales", ChartBar],
} as const;

export function updateSample(samples: Samples, key: Feature, value: number): Samples {
  if (key === "transfer") return { ...samples, transfer: value, stocktake: 0, bins: value === 2 ? 1 : 0 };
  return { ...samples, [key]: value };
}
export function stockByBin(branch: number, transfer = 0) {
  return branch ? [0, 5, 0, 1, 0, 0, transfer === 2 ? 10 : 6, 0] : [3, 0, 0, transfer ? 5 : 9, 0, 8, 0, 0];
}
function label(t: string, d: string) {
  return (
    <div className="paperTitle">
      <b>{t}</b>
      <small>{d}</small>
    </div>
  );
}
function line(title: string, value: ReactNode, total = false) {
  return (
    <div className={"readout" + (total ? " total" : "")}>
      <span>{title}</span>
      <b>{value}</b>
    </div>
  );
}
function flag(text: string, type: "green" | "warm-gray" | "blue" = "blue") {
  return <Tag type={type}>{text}</Tag>;
}
function facts(data: Record<string, number>) {
  return (
    <div className="facts">
      {Object.entries(data).map(([k, v]) => (
        <div key={k}>
          <small>{k}</small>
          <b>{v}</b>
        </div>
      ))}
    </div>
  );
}
function progress(steps: string[], done: number) {
  return (
    <div className="track">
      {steps.map((t, i) => (
        <span className={i < done ? "done" : ""} key={t}>
          <i />
          {t}
        </span>
      ))}
    </div>
  );
}

export function Sample({ feature, samples, choose, viewBins }: DemoProps) {
  const n = samples[feature] ?? 0;
  const [title, Icon] = headings[feature];
  const [group, page] = sectionPath[feature];
  const order = feature === "quote" && n === 1;
  const name = order ? "Sales order" : feature === "match" && n ? "Matched lines" : title;
  function sheet(code: string, children: ReactNode) {
    return (
      <div className="appDetail fo-app cds--g10">
        <div className="crumbs">
          <span>{group}</span>
          <i>/</i>
          {order ? "Orders" : feature === "reports" && n === 2 ? "Sales" : page}
        </div>
        <div className="sheet">
          <div className="topLine">
            <span className="contentIcon">
              <Icon size={20} />
            </span>
            <strong className="ty-heading03">{name}</strong>
            <small>{code}</small>
          </div>
          {children}
        </div>
      </div>
    );
  }
  function choices(labels: readonly string[], title: string) {
    return (
      <div className="choices" role="group" aria-label={title}>
        {labels.map((v, i) => (
          <button key={v} data-choose={i} aria-pressed={n === i} onClick={() => choose(i)}>
            {feature === "catalogue" && <i style={{ background: chairColours[i][1] }} />}
            {v}
          </button>
        ))}
      </div>
    );
  }
  function action(copy: ReactNode, steps: string[]) {
    const reset = n === steps.length;
    return (
      <div className="op">
        <strong aria-live="polite">{copy}</strong>
        <Button
          size={reset ? "sm" : "md"}
          className="do"
          kind={reset ? "ghost" : "primary"}
          renderIcon={reset ? Renew : ArrowRight}
          data-choose={reset ? 0 : n + 1}
          onClick={() => choose(reset ? 0 : n + 1)}
        >
          {reset ? "Reset example" : steps[n]}
        </Button>
      </div>
    );
  }
  switch (feature) {
    case "catalogue":
      return sheet(
        "COV–0" + (n + 1),
        <>
          <div className="productRow">
            <Chair i={n} />
            <div>
              {label("Cove lounge chair", chairFinishes[n])}
              <b className="amount">{money(chairPrices[n])}</b>
            </div>
          </div>
          {choices(["Oat", "Sage", "Clay"], "Choose a finish")}
        </>,
      );
    case "prices": {
      const price = [chairPrices[0], 4200, 3990][n];
      return sheet(
        "QT–0217",
        <>
          {label("Cove lounge chair × 2", "Oat Bouclé · COV–01")}
          {choices(["Retail", "Decorator", "Price list"], "Customer price")}
          {line("Unit price incl. VAT", money(price))}
          {line("Total incl. VAT", money(price * 2), true)}
        </>,
      );
    }
    case "reorder": {
      const pending = n * 6,
        qty = pending + 2 < 10 ? Math.ceil((16 - pending) / 6) * 6 : 0;
      return sheet(
        "LIN–03",
        <>
          {label("Linen cushion", "2 on hand · Reorder below 10 · Order up to 18")}
          <div className="meter" aria-hidden="true">
            <i style={{ width: "10%" }} />
            <i style={{ width: pending * 5 + "%" }} />
            <i style={{ width: qty * 5 + "%" }} />
          </div>
          {choices(["0 on order", "6 on order", "12 on order"], "Units already on order")}
          {line("Suggested order", qty ? qty + " units" : "None", true)}
        </>,
      );
    }
    case "purchase":
      return sheet(
        "PO–0084",
        <>
          {label("Clay Studio", "6 stoneware vases · Rosebank")}
          {progress(["Open", "On water", "Landed", "Received"], n + 3)}
          {action(n ? "6 on hand" : "6 to receive", ["Receive 6"])}
        </>,
      );
    case "bins":
      return sheet(
        "COV–01",
        <>
          {choices(["Sandton", "Rosebank"], "Showroom")}
          <table className="binTable">
            <thead>
              <tr>
                <th>Bin</th>
                <th>Product</th>
                <th>On hand</th>
              </tr>
            </thead>
            <tbody>
              {stockByBin(n, samples.transfer).map((count, i) =>
                count ? (
                  <tr key={i}>
                    <td>
                      {i < 4 ? "A" : "B"}0{(i % 4) + 1}
                    </td>
                    <td>Cove lounge chair</td>
                    <td>{count}</td>
                  </tr>
                ) : null,
              )}
            </tbody>
          </table>
        </>,
      );
    case "stocktake": {
      const expected = samples.transfer === 2 ? 16 : 12;
      return sheet(
        "ST–008",
        <>
          {label("Cove lounge chair", "Rosebank · " + expected + " on hand")}
          <div className="stepper">
            <span>Counted</span>
            <button aria-label="Count one fewer" disabled={n === 0} onClick={() => choose(n - 1)}>
              <Subtract size={20} />
            </button>
            <strong>{expected - 1 + n}</strong>
            <button aria-label="Count one more" disabled={n === 2} onClick={() => choose(n + 1)}>
              <Add size={20} />
            </button>
          </div>
          {line(
            "Difference",
            flag(["1 short", "Exact match", "1 extra"][n], n === 1 ? "green" : "warm-gray"),
          )}
        </>,
      );
    }
    case "transfer":
      return sheet(
        "TRF–0033",
        <>
          {label("4 Cove chairs", n === 2 ? "Received at Rosebank · B03" : "Sandton to Rosebank")}
          {facts({ Sandton: n ? 16 : 20, "In transit": n === 1 ? 4 : 0, Rosebank: n === 2 ? 16 : 12 })}
          {action(
            n === 2 ? (
              <button className="noteLink" onClick={viewBins}>
                View shelves <ArrowRight />
              </button>
            ) : n ? (
              "On the road"
            ) : (
              "Ready to send"
            ),
            ["Dispatch 4", "Receive 4"],
          )}
        </>,
      );
    case "delivery":
      return sheet(
        "SO–1042",
        <>
          {label("2 stoneware vases", "Rosebank · Delivery 06")}
          {progress(["Pick", "Pack", "Load", "Deliver"], n)}
          {action(["0 picked", "2 picked", "1 carton", "On board", "Delivered"][n], [
            "Scan pair",
            "Pack items",
            "Load van",
            "Deliver",
          ])}
        </>,
      );
    case "till": {
      const qty = n ? 2 : 1;
      return sheet(
        n === 2 ? "Paid" : "Rosebank",
        <>
          <div className="ticket">
            <table>
              <thead>
                <tr>
                  <th>Product</th>
                  <th>Qty</th>
                  <th>Price</th>
                  <th>Total</th>
                </tr>
              </thead>
              <tbody>
                <tr>
                  <td>Stoneware vase</td>
                  <td>{qty}</td>
                  <td>R640</td>
                  <td>{money(640 * qty)}</td>
                </tr>
              </tbody>
            </table>
            {line("Total incl. VAT", money(640 * qty), true)}
          </div>
          {action(n === 2 ? flag("Card recorded", "green") : "R640 each", [
            "Scan another",
            "Record card sale",
          ])}
        </>,
      );
    }
    case "quote":
      return sheet(
        order ? "SO–1042" : "QT–0351",
        <>
          {label("2 stoneware vases", "Rosebank · R1,280")}
          {facts({ "On hand": order ? 4 : 6, Held: order ? 2 : 0, Available: order ? 4 : 6 })}
          {action(order ? "2 held" : "Quoted", ["Accept & hold 2"])}
        </>,
      );
    case "layby": {
      const paid = 450 + n * 600;
      return sheet(
        "LB–0102",
        <>
          {label("Mesa coffee table", "R2,250 · R450 deposit · Due 30 June")}
          <div className="paybar">
            <span style={{ width: (paid / 2250) * 100 + "%" }} />
          </div>
          {line("Paid to date", money(paid))}
          {action(money(2250 - paid) + " left", Array(3).fill("Record R600"))}
        </>,
      );
    }
    case "returns":
      return sheet(
        "RTN–041",
        <>
          {label("1 Luna table lamp", "Till receipt T–0518 · R850")}
          {choices(["Restock", "Write off"], "Returned item condition")}
          {line("Credit note", "R850")}
          {line("Stock change", n ? "No change" : "+1 lamp", true)}
        </>,
      );
    case "match":
      return sheet(
        "June",
        <>
          <table>
            <thead>
              <tr>
                <th>Reference</th>
                <th>Type</th>
                <th>Amount</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>INV–1042</td>
                <td>Deposit</td>
                <td>R1,280</td>
              </tr>
            </tbody>
          </table>
          {line("Recorded payment", "R1,280")}
          {action(flag(n ? "Matched" : "Unmatched", n ? "green" : "warm-gray"), ["Match payment"])}
        </>,
      );
    case "schedule":
      return sheet(
        "MONTHLY",
        <>
          {label("Studio furniture hire", "Form Interiors · 1st of each month")}
          {line("Monthly amount", "R3,600")}
          {line("Next invoice", n ? "1 July" : "1 June")}
          {action(n ? "June posted" : "June due", ["Create invoice"])}
        </>,
      );
    case "period":
      return sheet(
        "BOOKS",
        <>
          {line("April", flag("Locked"))}
          {line("May", flag(n ? "Locked" : "Open", n ? "blue" : "green"))}
          {line("June", flag("Open", "green"))}
          {action(n ? "May closed" : "May reviewed", ["Lock May"])}
        </>,
      );
    case "reports": {
      const entries = [
        ["Linen cushion", "Cove ottoman", "Brass hook"],
        ["Cove lounge chair", "Mesa coffee table", "Luna table lamp"],
        ["Stoneware vase", "Luna table lamp", "Cove lounge chair"],
      ][n];
      const values = [
        ["2 left", "2 left", "1 left"],
        ["R48,000", "R12,500", "R7,680"],
        ["42 sold", "27 sold", "18 sold"],
      ][n];
      return sheet(
        "REPORTS",
        <>
          {choices(["Low stock", "Stock value", "June sales"], "Report")}
          <div className="rank">
            {entries.map((name, i) => (
              <div
                key={name}
                style={
                  {
                    "--pct":
                      [
                        [100, 100, 50],
                        [100, 26, 16],
                        [100, 64, 43],
                      ][n][i] + "%",
                  } as CSSProperties
                }
              >
                {line(name, values[i])}
              </div>
            ))}
          </div>
        </>,
      );
    }
  }
}
