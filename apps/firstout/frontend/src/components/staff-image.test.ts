import { QueryObserver } from "@tanstack/react-query";
import { expect, it, vi } from "vitest";

import { createQueryClient } from "@/lib/query-client";
import { staffImageQuery } from "./staff-image";

const busy = () => new Response(null, {
  status: 503,
  headers: { "Retry-After": "1", "Cache-Control": "no-store" },
});

it.each(["thumb", "card"])("recovers a mounted %s after the decoder is free", async (size) => {
  vi.useFakeTimers();
  const client = createQueryClient();
  const query = staffImageQuery(`/photo?size=${size}`);
  const image = new QueryObserver(client, query);
  const fetch = vi.fn().mockResolvedValueOnce(busy()).mockResolvedValueOnce(
    new Response(new Blob(["photo"]), { headers: { "Cache-Control": "private, immutable" } }),
  );
  vi.stubGlobal("fetch", fetch);
  const unsubscribe = image.subscribe(() => {});
  try {
    const pending = client.fetchQuery(query);
    await vi.advanceTimersByTimeAsync(999);
    expect(fetch).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(fetch).toHaveBeenCalledTimes(2);
    await pending;
    expect(await image.getCurrentResult().data?.blob.text()).toBe("photo");
    expect(image.getCurrentResult().data?.immutable).toBe(true);
  } finally {
    unsubscribe();
    client.clear();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

it("backs off and stops retrying a persistently busy photo", async () => {
  vi.useFakeTimers();
  const client = createQueryClient();
  const fetch = vi.fn(async () => busy());
  vi.stubGlobal("fetch", fetch);
  const image = new QueryObserver(client, staffImageQuery("/photo"));
  const unsubscribe = image.subscribe(() => {});
  try {
    await vi.advanceTimersByTimeAsync(2999);
    expect(fetch).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(fetch).toHaveBeenCalledTimes(6);
    expect(image.getCurrentResult().isError).toBe(true);
  } finally {
    unsubscribe();
    client.clear();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

it("cancels a pending retry when the staff session cache is cleared", async () => {
  vi.useFakeTimers();
  const client = createQueryClient();
  const fetch = vi.fn(async () => busy());
  vi.stubGlobal("fetch", fetch);
  const image = new QueryObserver(client, staffImageQuery("/photo"));
  const unsubscribe = image.subscribe(() => {});
  try {
    await vi.advanceTimersByTimeAsync(500);
    client.clear();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(fetch).toHaveBeenCalledTimes(1);
    expect(image.getCurrentResult().data).toBeUndefined();
  } finally {
    unsubscribe();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

it.each([404, 500, 503])("does not retry a %i without a retry hint", async (status) => {
  const client = createQueryClient();
  const fetch = vi.fn(async () => new Response(null, { status }));
  vi.stubGlobal("fetch", fetch);
  try {
    await expect(client.fetchQuery(staffImageQuery("/photo"))).rejects.toMatchObject({ status });
    expect(fetch).toHaveBeenCalledTimes(1);
  } finally {
    client.clear();
    vi.unstubAllGlobals();
  }
});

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
