import { Fragment, useState, useRef, useEffect, useSyncExternalStore } from "react";
import Image from "next/image";
import { Button, Tag, Tile } from "@carbon/react";
import {
  ArrowRight,
  ArrowLeft,
  ArrowDown,
  ArrowUp,
  Money,
  Tag as Sell,
  Catalog,
  ShoppingCart,
  DeliveryTruck,
  InventoryManagement,
  Finance,
  ChartLine,
  Home,
  Settings,
  Delivery,
  Receipt,
  Purchase,
  ChevronDown,
  Search,
  Renew,
  Close,
  Menu,
  Document,
  Add,
  Subtract,
} from "@carbon/icons-react";
import { Actor, Shelf } from "./actors";
import { actors, chapters, money, type Feature } from "./content";
import { demoArea, groups, locations, views, steps, products, parentOf, detailText } from "./demo-data";

const icons = {
  Home,
  Money,
  Tag: Sell,
  Catalog,
  ShoppingCart,
  DeliveryTruck,
  InventoryManagement,
  Finance,
  ChartLine,
  Settings,
};
type Destination = Feature | number | "teams" | "salesReport" | "stockReport";
type Navigate = (page: Destination, row?: number) => void;
const summary = (branch: number, transfer: number) =>
  [
    [12480 - (transfer === 1 ? 4 : 0), 346, 18, 42],
    [4610 - (transfer ? 4 : 0), 125, 6, 24],
    [7870 + (transfer === 2 ? 4 : 0), 221, 12, 18],
  ][branch];

function StockTip({ count, rail = false }: { count: number; rail?: boolean }) {
  return (
    <Shelf where={rail ? "middle marginNote" : "middle"}>
      {count} products are running low. Your buyer can check incoming orders before spending more.
    </Shelf>
  );
}

function Dashboard({
  branch,
  transfer,
  open,
  rail,
}: {
  branch: number;
  transfer: number;
  open: Navigate;
  rail: boolean;
}) {
  const stats = summary(branch, transfer);
  const shortcuts = [
    ["New sale", Money, "Start a customer sale", demoArea.till],
    ["Purchase order", Purchase, "Build a supplier order", demoArea.purchaseOrders],
    ["Receive stock", Delivery, "Review stock ready to receive", "purchase"],
  ] as const;
  const tiles = [
    [
      "Stock on hand",
      InventoryManagement,
      "units",
      branch ? locations[branch] : "Across your locations",
      demoArea.stock,
    ],
    ["On order", Delivery, "units", "Awaiting stock receipt", demoArea.purchaseOrders],
    ["Low-stock products", Catalog, "products", "Only 1–2 units remaining", "reports"],
    ["Open laybys", Receipt, "active", "Outstanding balances", "layby"],
  ] as const;
  return (
    <>
      <div className="dashTitle">
        <div>
          <h3 tabIndex={-1} className="ty-heading05">
            Home
          </h3>
          <p className="ty-body01">Your daily overview. See what needs attention and keep things moving.</p>
        </div>
        <Button renderIcon={ArrowRight} onClick={() => open(demoArea.till)}>
          Open till
        </Button>
      </div>
      <div className="deskIntro">
        <div className="welcome">
          <span className="contentIcon">
            <Home size={24} />
          </span>
          <small className="ty-label01">TODAY’S BRIEFING</small>
          <h4 className="ty-heading05">Hello, Jo.</h4>
          <p className="ty-body01">
            {stats[2]} low-stock products and {stats[3]} open laybys. Review your stock and customer
            commitments in one place.
          </p>
          <Button
            renderIcon={ArrowRight}
            kind="ghost"
            size="sm"
            onClick={() => {
              const e = document.getElementById("priorities");
              e?.focus({ preventScroll: true });
              e?.scrollIntoView({ block: "center" });
            }}
          >
            Review priorities
          </Button>
        </div>
        <div className="shortcuts">
          <h4 className="ty-heading03">Make your next move</h4>
          <div>
            {shortcuts.map(([title, Icon, sub, key]) => (
              <button key={title} className="quick" onClick={() => open(key)}>
                <span className="contentIcon">
                  <Icon size={24} />
                </span>
                <strong>{title}</strong>
                <span>{sub}</span>
                <ArrowRight size={20} />
              </button>
            ))}
          </div>
        </div>
      </div>
      {!rail && <StockTip count={stats[2]} />}
      <div className="metrics">
        {tiles.map(([title, Icon, unit, text, key], i) => (
          <button key={title} className={"measure" + (i === 2 ? " warn" : "")} onClick={() => open(key)}>
            <Tile>
              <div>
                <span>{title}</span>
                <span className="contentIcon">
                  <Icon size={20} />
                </span>
              </div>
              <div className="ty-heading05">
                {stats[i].toLocaleString("en-US")} <span className="ty-body01">{unit}</span>
              </div>
              <small className="ty-label01">{text}</small>
            </Tile>
          </button>
        ))}
      </div>
      <div id="priorities" tabIndex={-1}>
        <section className="taskList">
          <h4 className="ty-heading03">Needs attention</h4>
          <table>
            <thead>
              <tr>
                <th>Task</th>
                <th>Status</th>
                <th>Action</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>Linen cushion</td>
                <td>
                  <Tag>2 left</Tag>
                </td>
                <td>
                  <Button kind="ghost" size="sm" onClick={() => open("reports")} renderIcon={ArrowRight}>
                    Review stock
                  </Button>
                </td>
              </tr>
              <tr>
                <td>June statement</td>
                <td>
                  <Tag>Unmatched</Tag>
                </td>
                <td>
                  <Button
                    kind="ghost"
                    size="sm"
                    renderIcon={ArrowRight}
                    onClick={() => open(demoArea.reconciliation)}
                  >
                    Reconcile
                  </Button>
                </td>
              </tr>
            </tbody>
          </table>
        </section>
        <section className="taskList">
          <h4 className="ty-heading03">Recent movements</h4>
          <table>
            <thead>
              <tr>
                <th>Movement</th>
                <th>Reference</th>
                <th>When</th>
              </tr>
            </thead>
            <tbody>
              <tr>
                <td>
                  <Tag type="green">Receive</Tag>
                </td>
                <td>PO–0084</td>
                <td>5 mins ago</td>
              </tr>
              <tr>
                <td>
                  <Tag>Sale</Tag>
                </td>
                <td>T–0518</td>
                <td>1 hour ago</td>
              </tr>
            </tbody>
          </table>
        </section>
      </div>
    </>
  );
}
const normal = (s: string) => s.toLowerCase().trim().replaceAll("–", "-");
function status(text: string) {
  const type = ["Matched", "Paid", "Received"].includes(text)
    ? "green"
    : ["Picking", "Packed", "Picked"].includes(text)
      ? "blue"
      : text === "On water"
        ? "purple"
        : "gray";
  return <Tag type={type}>{text}</Tag>;
}
export function recordRows(area: number, transfer: number) {
  const rows: readonly (readonly (number | string)[])[] =
    (views[area]?.slice(4) as readonly (readonly (number | string)[])[]) ?? [];
  return rows.map((r, n) => ({
    n,
    r: area === demoArea.stock && !n && transfer === 1 ? [r[0], 28, r[2], 28, r[4]] : r,
  }));
}
function Records({
  area,
  open,
  index,
  transfer,
}: {
  area: number;
  open: Navigate;
  index: number;
  transfer: number;
}) {
  const [query, filter] = useState("");
  const [sort, setSort] = useState({ column: -1, asc: true });
  const [selected, select] = useState(index);
  const view = views[area]!;
  const [title, key, action, columns] = view;
  const rows = recordRows(area, transfer).filter(({ r }) => normal(r.join(" ")).includes(normal(query)));
  const { column, asc } = sort;
  if (column !== -1)
    rows.sort(
      (a, b) =>
        String(a.r[column]).localeCompare(String(b.r[column]), "en", { numeric: true }) * (asc ? 1 : -1),
    );
  const current = rows.find(({ n }) => n === selected) ?? rows[0];
  return (
    <>
      <div className="crumbs">
        <span>{groups[parentOf[area]][0]}</span>
        <i>/</i>
        {title}
      </div>
      <div className="dashTitle">
        <div>
          <h3 tabIndex={-1} className="ty-heading05">
            {title}
          </h3>
          <p>{detailText[area]}</p>
        </div>
        <Button size="md" renderIcon={ArrowRight} onClick={() => open(key)}>
          {action}
        </Button>
      </div>
      <div className="gridTools">
        <label>
          <Search />
          <input
            type="search"
            value={query}
            onChange={(e) => filter(e.target.value)}
            placeholder="Search records"
            aria-label={"Search " + title.toLowerCase()}
          />
        </label>
        {query && (
          <Button kind="ghost" size="sm" onClick={() => filter("")}>
            Clear
          </Button>
        )}
      </div>
      <div className="listLayout">
        <div>
          <div className="listTitle">
            <h4 className="ty-heading03">{title}</h4>
            <span className="ty-label01">
              {rows.length} {rows.length === 1 ? "record" : "records"}
            </span>
          </div>
          <div className="tablebox">
            <table>
              <thead>
                <tr>
                  {columns.map((k, i) => (
                    <th
                      key={k}
                      scope="col"
                      aria-sort={column !== i ? "none" : asc ? "ascending" : "descending"}
                    >
                      <button onClick={() => setSort({ column: i, asc: i !== column || !asc })}>
                        {k}
                        {column === i && (asc ? <ArrowUp /> : <ArrowDown />)}
                      </button>
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {rows.map(({ r, n }) => (
                  <tr key={n} className={current?.n === n ? "chosen" : ""} onClick={() => select(n)}>
                    {r.map((v, j) => (
                      <td key={j}>
                        {!j ? (
                          <button aria-pressed={current?.n === n}>{v}</button>
                        ) : columns[j] === "Status" ? (
                          status(String(v))
                        ) : (
                          v
                        )}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
            {!rows.length && (
              <div className="emptyMsg">
                No matching records.{" "}
                <Button kind="ghost" size="sm" onClick={() => filter("")}>
                  Clear search
                </Button>
              </div>
            )}
          </div>
        </div>
        <div className="detailsView" aria-live="polite">
          {current ? (
            <>
              <h4 className="ty-heading03">{current.r[0]}</h4>
              <dl>
                {columns.slice(1).map((field, i) => (
                  <div key={field}>
                    <dt>{field}</dt>
                    <dd>{current.r[i + 1]}</dd>
                  </div>
                ))}
              </dl>
            </>
          ) : (
            <p>Select a record to see details.</p>
          )}
        </div>
      </div>
    </>
  );
}

function Till({ open, paid, setPaid }: { open: Navigate; paid: boolean; setPaid: (value: boolean) => void }) {
  const [cart, setCart] = useState([1, 0, 0, 0]);
  const total = cart.reduce((sum, n, i) => sum + n * products[i][2], 0);
  function adjust(index: number, change: number) {
    setCart((c) => c.map((n, i) => (i === index ? n + change : n)));
  }
  return (
    <>
      <div className="dashTitle">
        <div>
          <h3 tabIndex={-1} className="ty-heading05">
            Till
          </h3>
          <p>{detailText[5]}</p>
        </div>
        <Button size="sm" kind="ghost" renderIcon={ArrowRight} onClick={() => open("till")}>
          Till example
        </Button>
      </div>
      <div className="tillGrid">
        <section>
          <div className="listTitle">
            <h4 className="ty-heading03">Products</h4>
            <span className="ty-label01">Rosebank</span>
          </div>
          <div className="pickTiles">
            {products.map(([title, sku, amt], i) => (
              <button key={sku} disabled={paid} onClick={() => adjust(i, 1)}>
                <span className="contentIcon">
                  <Catalog />
                </span>
                <strong>{title}</strong>
                <small>{sku}</small>
                <span>
                  {money(amt)} <Add />
                </span>
              </button>
            ))}
          </div>
        </section>
        <section className="cart">
          <div className="listTitle">
            <h4 className="ty-heading03">{paid ? "Receipt" : "Current sale"}</h4>
            {paid ? <Tag type="green">Paid</Tag> : <span className="ty-label01">Walk-in customer</span>}
          </div>
          <table>
            <thead>
              <tr>
                <th>Product</th>
                <th>Qty</th>
                <th>Total</th>
                <th aria-label="Remove item" />
              </tr>
            </thead>
            <tbody>
              {cart.map((qty, i) =>
                qty ? (
                  <tr key={i}>
                    <td>{products[i][0]}</td>
                    <td>{qty}</td>
                    <td>{money(products[i][2] * qty)}</td>
                    <td>
                      {!paid && (
                        <button onClick={() => adjust(i, -1)} aria-label={"Remove one " + products[i][0]}>
                          <Subtract />
                        </button>
                      )}
                    </td>
                  </tr>
                ) : null,
              )}
            </tbody>
          </table>
          {!total && <p className="emptyMsg">Select a product to add it to the basket.</p>}
          <div className="payLine">
            <span>Total incl. VAT</span>
            <strong>{money(total)}</strong>
          </div>
          <div className="payControls">
            <Button
              size="md"
              renderIcon={paid ? Renew : ArrowRight}
              disabled={!total}
              onClick={() => {
                if (paid) setCart([0, 0, 0, 0]);
                setPaid(!paid);
              }}
            >
              {paid ? "New sale" : "Record card sale"}
            </Button>
          </div>
        </section>
      </div>
    </>
  );
}

function Find({ open, transfer }: { open: Navigate; transfer: number }) {
  const [query, search] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const q = normal(query);
  const results = [];
  if (q) {
    for (const [name, icon, link] of groups) {
      const Icon = icons[icon];
      const pages = typeof link === "object" ? link : [[name, link] as const];
      for (const [title, key] of pages)
        if (normal(title).includes(q))
          results.push(
            <button key={title} onClick={() => open(key)}>
              <Icon />
              <span>{title}</span>
              <small>{name}</small>
            </button>,
          );
    }
    views.forEach((v, a) => {
      if (!v || a === demoArea.till) return;
      for (const { r, n } of recordRows(a, transfer))
        if (normal(r.join(" ")).includes(q))
          results.push(
            <button key={a + "-" + n} onClick={() => open(a, n)}>
              <Document />
              <span>
                {r[0]} · {r[1]}
              </span>
              <small>{v[0]}</small>
            </button>,
          );
    });
  }
  return (
    <div
      id="find"
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) search("");
      }}
      onKeyDown={(e) => {
        const items = Array.from(e.currentTarget.querySelectorAll("button")),
          i = items.findIndex((b) => b === e.target);
        if (e.key === "Escape") {
          e.stopPropagation();
          search("");
          input.current?.focus();
        }
        if (e.key === "Enter" && i === -1) items[0]?.click();
        if (e.key === "ArrowDown") {
          e.preventDefault();
          items[i + 1]?.focus();
        }
        if (e.key === "ArrowUp") {
          e.preventDefault();
          (items[i - 1] ?? input.current)?.focus();
        }
      }}
    >
      <label htmlFor="appSearch">
        <Search />
      </label>
      <input
        ref={input}
        value={query}
        onChange={(e) => search(e.target.value)}
        id="appSearch"
        type="search"
        placeholder="Search…  /"
        aria-label="Search demo products, pages and records"
        autoComplete="off"
      />
      {q && (
        <div id="hits" onClick={() => search("")}>
          {results.length ? results.slice(0, 6) : <p>No matching sample records.</p>}
        </div>
      )}
    </div>
  );
}

const phone = "(max-width:760px)";
function subscribe(fn: () => void) {
  const m = matchMedia(phone);
  m.addEventListener("change", fn);
  return () => m.removeEventListener("change", fn);
}
type WorkspaceProps = {
  visit: (feature: Feature, value?: number) => void;
  stage: number;
  run: (n: number) => void;
  transfer: number;
  reset: () => void;
  following: boolean;
};
export function Workspace({ visit, stage, run, transfer, reset, following }: WorkspaceProps) {
  const [page, showPage] = useState<{ area: number; index: number }>({ area: demoArea.home, index: 0 });
  const [branch, setBranch] = useState(0);
  const [paid, setPaid] = useState(false);
  const [expanded, expand] = useState(-1);
  const [collapsed, collapse] = useState(false);
  const [drawer, slide] = useState(false);
  const compact = useSyncExternalStore(
    subscribe,
    () => matchMedia(phone).matches,
    () => false,
  );
  const step = stage >= 0 ? steps[stage] : undefined;
  const area = step?.[0] ?? page.area,
    index = step?.[4] ?? page.index;
  const visible = compact ? drawer : !collapsed;
  const rail = !compact && visible && expanded === -1 && area === demoArea.home;
  const ref = useRef<HTMLElement>(null);
  const open: Navigate = (dest, index = 0) => {
    slide(false);
    setPaid(false);
    run(-1);
    if (typeof dest === "number") {
      showPage({ area: dest, index });
      expand(collapsed || dest === demoArea.home || dest === demoArea.till ? -1 : parentOf[dest]);
      requestAnimationFrame(() => {
        ref.current?.querySelector("h3")?.focus({ preventScroll: true });
        if ((ref.current?.getBoundingClientRect().top ?? 0) < 0) ref.current?.scrollIntoView();
      });
    } else if (dest === "teams") document.getElementById("teams")?.scrollIntoView();
    else if (dest === "salesReport" || dest === "stockReport")
      visit("reports", dest === "salesReport" ? 2 : 1);
    else visit(dest);
  };
  useEffect(() => {
    if (!step) return;
    const btn = document.getElementById("tourNext");
    btn?.focus({ preventScroll: true });
    btn?.closest(".tour")?.scrollIntoView({ block: "start" });
  }, [step]);
  const title = views[area]?.[0];
  const help =
    area === demoArea.till && paid
      ? "The sale is on the receipt. Staff can check the price and quantity if the customer brings an item back."
      : area !== demoArea.home
        ? detailText[area]
        : "Start the day knowing what’s running low, what’s on order and which customers still have a balance to pay.";
  return (
    <>
      {step ? (
        <section className="tour" aria-label="Product tour" data-place="">
          <div id="guideActor" className="perch" aria-hidden="true">
            {!following && <Actor name={actors[step[1]]} />}
          </div>
          <div className="explain" aria-live="polite">
            <small>
              <span>{chapters.find((c) => c[0] === step[1])?.[2]} / </span>Step {stage + 1} of {steps.length}
            </small>
            <h3>{step[2]}</h3>
            <p>{step[3]}</p>
          </div>
          <div className="tourBtns">
            <button id="tourBack" disabled={!stage} aria-label="Previous step" onClick={() => run(stage - 1)}>
              <ArrowLeft />
            </button>
            <button
              className="button small"
              id="tourNext"
              onClick={() => (stage === steps.length - 1 ? open(demoArea.home) : run(stage + 1))}
            >
              {stage === steps.length - 1 ? "Finish" : "Next"} <ArrowRight />
            </button>
          </div>
          <button id="tourClose" aria-label="End tour" onClick={() => open(area, index)}>
            <Close />
          </button>
        </section>
      ) : (
        <Shelf where="front" far>
          {help}
        </Shelf>
      )}
      <section
        ref={ref}
        id="demo"
        className={"screen fo-app cds--g10" + (visible ? "" : " compact")}
        aria-label="Interactive Firstout demo with sample data"
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            if (drawer) slide(false);
            else if (step) open(area, index);
          }
          if (e.key === "/" && !(e.target instanceof HTMLInputElement)) {
            e.preventDefault();
            document.getElementById("appSearch")?.focus();
          }
        }}
      >
        <div className="chrome cds--g100">
          <button
            id="sideToggle"
            aria-controls="appNav"
            aria-label={visible ? "Collapse navigation" : "Expand navigation"}
            aria-expanded={visible}
            onClick={() => (compact ? slide(!drawer) : collapse(!collapsed))}
          >
            {visible ? <Close size={20} /> : <Menu size={20} />}
          </button>
          <button className="homeMark" onClick={() => open(demoArea.home)} aria-label="Firstout home in demo">
            <span className="mini">
              <Image unoptimized width={32} height={32} alt="Firstout" src="/brand/mark-on-dark.png" />
            </span>
          </button>
          <span className="organisation">Oak &amp; Loom</span>
          <span className="demoBadge">Demo</span>
          <Find open={open} transfer={transfer} />
          <span className="exampleUser">Jo Meyer</span>
          <button
            id="resetDemo"
            aria-label="Reset demo"
            title="Reset demo"
            onClick={() => {
              open(demoArea.home);
              setBranch(0);
              reset();
            }}
          >
            <Renew size={20} />
          </button>
        </div>
        <div className="workbody">
          <aside id="appNav" className="cds--g100" aria-label="Firstout sections">
            {groups.map(([name, icon, dest], i) => {
              const Icon = icons[icon],
                fold = typeof dest === "object",
                unfold = fold && visible && expanded === i;
              return (
                <Fragment key={name}>
                  <button
                    className={"parent" + (parentOf[area] === i && !unfold ? " current" : "")}
                    title={name}
                    aria-label={name}
                    aria-expanded={fold ? unfold : undefined}
                    onClick={() => {
                      if (fold) {
                        collapse(false);
                        expand(unfold ? -1 : i);
                      } else open(dest);
                    }}
                  >
                    <Icon />
                    <span>{name}</span>
                    {fold && <ChevronDown />}
                  </button>
                  {unfold &&
                    dest.map(([label, link]) => (
                      <button
                        key={label}
                        onClick={() => open(link)}
                        className={"child" + (link === area ? " current" : "")}
                      >
                        {label}
                      </button>
                    ))}
                </Fragment>
              );
            })}
            {rail && <StockTip count={summary(branch, transfer)[2]} rail />}
          </aside>
          {compact && drawer && (
            <button id="scrim" aria-label="Close demo navigation" onClick={() => slide(false)} />
          )}
          <div id="panel" inert={compact && drawer}>
            {area === demoArea.home ? (
              <Dashboard branch={branch} transfer={transfer} open={open} rail={rail} />
            ) : area === demoArea.till ? (
              <Till open={open} paid={paid} setPaid={setPaid} />
            ) : (
              <Records
                key={area + "-" + index + "-" + stage}
                area={area}
                index={index}
                transfer={transfer}
                open={open}
              />
            )}
            <div className="scope">
              <span>Sample data</span>
              {area !== demoArea.home ? (
                <Button kind="ghost" size="sm" onClick={() => open(demoArea.home)} renderIcon={ArrowRight}>
                  Back to Home
                </Button>
              ) : (
                <div className="select">
                  <select
                    aria-label="Example stock and layby counts by location"
                    value={branch}
                    onChange={(e) => setBranch(Number(e.target.value))}
                  >
                    {locations.map((l, i) => (
                      <option value={i} key={l}>
                        {l}
                      </option>
                    ))}
                  </select>
                  <ChevronDown />
                </div>
              )}
            </div>
          </div>
        </div>
      </section>
      <Shelf where="review" far>
        {area !== demoArea.home
          ? title + " — " + help
          : branch
            ? locations[branch] +
              " has " +
              summary(branch, transfer)[0].toLocaleString("en-US") +
              " units on hand. Compare branches to see where a transfer could save you a supplier order."
            : "One branch may be short while another has stock to spare. Compare locations before placing a supplier order."}
      </Shelf>
    </>
  );
}
