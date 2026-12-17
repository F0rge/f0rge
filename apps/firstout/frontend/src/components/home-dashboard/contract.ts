// The seam of the Home page: the page shell (shell/: grid, arranging, library, side panel) and the widgets
// (widgets/: one chart each) both import this and the queries, never each other's files. The shell gets the widgets
// from widgets/registry.tsx alone.
import type { ComponentType } from "react";

import type { AuthUser } from "@/lib/api";
import type { components } from "@/lib/generated/api-schema";

type Schema = components["schemas"];
export type HomeLayout = Schema["HomeLayout-Output"];
export type HomeLayoutWidget = Schema["HomeLayoutWidget"];
export type WidgetKey = HomeLayoutWidget["key"];
export type Size = HomeLayoutWidget["size"];
export type RunningLowRule = HomeLayout["running_low"];

export interface WidgetDef {
  key: WidgetKey;
  title: string;
  /** The question it answers, in the reader's words. Shown in the library. */
  question: string;
  group: "Buying" | "Sales" | "Stock" | "Money";
  /** Sizes it can take, smallest first, and the one it starts at. */
  sizes: Size[];
  size: Size;
  /** Who the API answers. The library and the page leave the widget out for everyone else. */
  allowed: (user: AuthUser | null) => boolean;
  /** Rows it takes on a phone at m or l, default 2. */
  phoneRows?: 2 | 3;
  /** Follows the page's period and location. The shell shows those controls only when one of these is on the page. */
  period?: boolean;
  /** Fills the box the shell gives it (no own title, background or padding) and never overflows it. */
  Body: ComponentType<{ size: Size }>;
  /** One short line beside the title. Renders null while loading. */
  Summary?: ComponentType;
  /** The numbers behind the chart as a table, settings when it has any, and a link to the full page. Side panel. */
  Detail: ComponentType;
}

/** Columns and rows per size: 12 columns wide, 6 on a tablet, 2 on a phone. Every row has the same height. */
export const CELLS: Record<Size, { wide: [number, number]; mid: [number, number]; narrow: [number, number] }> = {
  s: { wide: [3, 1], mid: [3, 1], narrow: [1, 1] },
  m: { wide: [6, 2], mid: [6, 2], narrow: [2, 2] },
  l: { wide: [12, 2], mid: [6, 2], narrow: [2, 2] },
};

/**
 * Colour means something or it is not used. Checked for colour-blind readers on white (blue with Firstout's purple is not
 * tellable apart, which is why shoppers are teal).
 * now: this period, the thing itself. before: the period before, or the rest. shop: shoppers asking on the shop.
 * soon: act soon. late: late, overdue, none left or a fall. good: a rise.
 */
export const INK = {
  now: "#0f62fe", nowSoft: "#d0e2ff", before: "#a8a8a8", shop: "#009d9a", soon: "#eb6200", late: "#da1e28", good: "#198038",
  /** Older or later, light to dark. */
  lateness: ["#ff8389", "#da1e28", "#750e13"], age: ["#78a9ff", "#0f62fe", "#002d9c"],
} as const;

export const DEFAULT_RUNNING_LOW: RunningLowRule = { max_on_hand: 2, days: 60, include_do_not_reorder: false };
