import type { Entry, Listings } from "../room-data";

export function mountRoom(
  document: Document,
  options: {
    entry: Entry;
    listings: Listings;
    signal: AbortSignal;
    visit: (href?: string) => void;
    onTransition: (message: string | null) => void;
  },
): Promise<void>;
