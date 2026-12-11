import { QueryObserver } from "@tanstack/react-query";
import { expect, it, vi } from "vitest";

import { createQueryClient } from "@/lib/query-client";
import { staffImageQuery } from "./staff-image";

it.each([401, 403])("removes a mounted sibling photo after an image request returns %i", async (status) => {
  const refreshIdentity = vi.fn(async () => {});
  const client = createQueryClient(refreshIdentity);
  const first = staffImageQuery("/photo/first");
  const second = staffImageQuery("/photo/second");
  const fetch = vi.fn().mockResolvedValueOnce(new Response(new Blob(["first"]), {
    headers: { "Cache-Control": "private, immutable" },
  })).mockResolvedValueOnce(new Response(null, { status }));
  vi.stubGlobal("fetch", fetch);
  const mounted = new QueryObserver(client, first);
  const unsubscribe = mounted.subscribe(() => {});
  try {
    await client.fetchQuery(first);
    expect(await mounted.getCurrentResult().data?.blob.text()).toBe("first");
    await expect(client.fetchQuery(second)).rejects.toMatchObject({ status });
    expect(mounted.getCurrentResult().data).toBeUndefined();
    expect(refreshIdentity).toHaveBeenCalledTimes(1);
  } finally {
    unsubscribe();
    client.clear();
    vi.unstubAllGlobals();
  }
});
