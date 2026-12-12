import type { Entry, Listings } from "../room-data";

// The snapshot crosses renderer lifetimes only. No WebGL resources or DOM nodes.
type View = "room" | "plan" | "pieces";
type CameraState = {
  view: View;
  selected: Entry["id"];
  activePhoto: number;
  evening: boolean;
  hidePins: boolean;
  pose: number[];
  lastRoom?: number[];
  returnView: View;
  scale: number;
  panX: number;
  panZ: number;
  scroll: number;
};

export type Snapshot = (still: HTMLCanvasElement | null) => CameraState;

export function mountRoom(
  document: Document,
  options: {
    entry: Entry;
    listings: Listings;
    saved: CameraState | null;
    fine: boolean;
    signal: AbortSignal;
    visit: (href?: string) => void;
    onFallback: () => void;
    onDialog: (open: boolean) => void;
  },
): Promise<Snapshot | undefined>;
