"use client";
// The twelve Home widgets. `allowed` mirrors the API's permission checks (routers/home.py).
import { canMutateBooks, type AuthUser } from "@/lib/api";
import type { WidgetDef } from "../contract";
import * as B from "./buying";
import * as M from "./money";
import * as S from "./sales";
import { canOpen, HREF } from "./links";

const signedIn = (user: AuthUser | null) => user !== null;
/** require_home_performance: books.mutate, catalogue.mutate or po.raise, the same people who see the Sales report (as page.tsx decides). */
const salesFigures = (user: AuthUser | null) => canOpen(user, HREF.sales);

export const WIDGETS: WidgetDef[] = [
  { key: "to-order", title: "Sold, needs ordering", question: "What have customers asked for that we still have to buy?", group: "Buying", sizes: ["s", "m", "l"], size: "m", phoneRows: 3,
    allowed: signedIn,
    Body: B.ToOrderBody, Summary: B.ToOrderSummary, Detail: B.ToOrderDetail },
  { key: "running-low", title: "Running low", question: "What sells and is nearly out?", group: "Buying", sizes: ["s", "m", "l"], size: "m", phoneRows: 3,
    allowed: signedIn,
    Body: B.RunningLowBody, Summary: B.RunningLowSummary, Detail: B.RunningLowDetail },
  { key: "arriving", title: "Stock arriving", question: "What is on its way, and is any of it late?", group: "Buying", sizes: ["s", "m", "l"], size: "m",
    allowed: signedIn,
    Body: B.ArrivingBody, Summary: B.ArrivingSummary, Detail: B.ArrivingDetail },
  { key: "sales", title: "Sales", question: "How are we doing against the period before?", group: "Sales", sizes: ["s", "m", "l"], size: "l", period: true,
    allowed: salesFigures,
    Body: S.SalesBody, Summary: S.SalesSummary, Detail: S.SalesDetail },
  { key: "categories", title: "Sales by category", question: "What kind of furniture is selling?", group: "Sales", sizes: ["m"], size: "m", period: true,
    allowed: salesFigures,
    Body: S.CategoriesBody, Summary: S.CategoriesSummary, Detail: S.CategoriesDetail },
  { key: "locations", title: "Sales by location", question: "Which shop is selling?", group: "Sales", sizes: ["m"], size: "m", period: true,
    allowed: salesFigures,
    Body: S.LocationsBody, Summary: S.LocationsSummary, Detail: S.LocationsDetail },
  { key: "best-sellers", title: "Best sellers", question: "Which products bring in the most?", group: "Sales", sizes: ["m", "l"], size: "m", phoneRows: 3, period: true,
    allowed: salesFigures,
    Body: S.BestSellersBody, Summary: S.BestSellersSummary, Detail: S.BestSellersDetail },
  { key: "orders", title: "Orders in progress", question: "Where are our customers’ orders stuck?", group: "Sales", sizes: ["s", "m", "l"], size: "m",
    allowed: signedIn,
    Body: S.OrdersBody, Summary: S.OrdersSummary, Detail: S.OrdersDetail },
  { key: "stock-age", title: "Stock by age", question: "How much money is sitting in old stock?", group: "Stock", sizes: ["s", "m", "l"], size: "m",
    allowed: signedIn,
    Body: M.StockAgeBody, Summary: M.StockAgeSummary, Detail: M.StockAgeDetail },
  { key: "owed", title: "Money owed to you", question: "Who still has to pay, and how late are they?", group: "Money", sizes: ["s", "m", "l"], size: "m",
    allowed: canMutateBooks,
    Body: M.OwedBody, Summary: M.OwedSummary, Detail: M.OwedDetail },
  { key: "bills", title: "Bills to pay", question: "What do we have to pay, and when?", group: "Money", sizes: ["s", "m", "l"], size: "m",
    allowed: canMutateBooks,
    Body: M.BillsBody, Summary: M.BillsSummary, Detail: M.BillsDetail },
  { key: "cash", title: "Cash in and out", question: "Is more coming in than going out?", group: "Money", sizes: ["s", "m", "l"], size: "m",
    allowed: canMutateBooks,
    Body: M.CashBody, Summary: M.CashSummary, Detail: M.CashDetail },
];
