import { afterEach, describe, expect, it, vi } from "vitest";
import { follow, framePlan, perPack, ScrubFrames, unpack, width } from "./scrub";
import { products } from "./products";

describe.each(Object.values(products))("$name scrubbing", (product) => {
  const { media, sections, sheets } = product;
  const last = sheets * perPack - 1;
  const sample = (index: number, frame: number, near: number) => framePlan(product, index, frame / last, near);

  it("chooses one full-size pose on either side of every pack boundary", () => {
    expect([width, product.height]).toEqual([1920, product === products.delphine ? 1990 : 1920]);
    const locations = new Set<string>();
    for (let frame = 0; frame <= last; frame++) {
      const current = sample(1, frame, 2);
      expect(current.frame).toBe(frame);
      const first = current.nearby[0];
      locations.add(first.url + "#" + first.slot);
      expect(first.slot).toBeLessThan(perPack);
      if (frame % sheets === 0) {
        expect(first.url).toBe(media + "/" + sections[1].id + "-hd-0.bin");
        expect(first.slot).toBe(frame / sheets);
      }
      expect(current.urls.length).toBeLessThanOrEqual(4);
      expect(current.nearby.length).toBeLessThanOrEqual(4);
      for (const pose of current.nearby) expect(current.urls).toContain(pose.url);
    }
    expect(locations.size).toBe(last + 1);
    expect(sample(0, 11.49, 1).frame).toBe(11);
    expect(sample(0, 11.51, 1).frame).toBe(12);
  });

  it("prepares the adjoining assembled pose from either direction", () => {
    for (const index of [0, 2]) {
      expect(sample(1, last, index).nearby).toContainEqual(sample(index, last, 1).nearby[0]);
    }
    expect(sample(0, 0, -1).urls).toHaveLength(1);
    expect(sample(sections.length - 1, last, sections.length).urls).toHaveLength(3);
  });
});

it("tracks elapsed time, reverses immediately, and skips distant chapters", () => {
  const halfway = follow(0, .4, 8);
  expect(follow(halfway, .4, 8)).toBeCloseTo(follow(0, .4, 16));
  expect(follow(halfway, 0, 8)).toBeLessThan(halfway);
  expect(follow(.4501, .45, 8)).toBe(.45);
  expect(follow(0, 4, 8)).toBe(4);
});

// Exercise the binary format with identifiable payloads at the browser decoder boundary.
function pack(values = Array.from({ length: 12 }, (_, frame) => frame)) {
  const header = new DataView(new ArrayBuffer(48));
  const parts = values.map(String);
  parts.forEach((value, frame) => header.setUint32(frame * 4, value.length, true));
  return new Blob([header.buffer, ...parts]);
}

it("slices the individual WebPs and rejects damaged packs", async () => {
  const data = pack();
  const frames = await unpack(data);
  expect(frames).toHaveLength(12);
  expect(frames[11].type).toBe("image/webp");
  await expect(frames[11].text()).resolves.toBe("11");
  await expect(unpack(data.slice(0, -1))).rejects.toThrow();
  await expect(unpack(new Blob([data, "extra"]))).rejects.toThrow();
  await expect(unpack(new Blob([new ArrayBuffer(48)]))).rejects.toThrow();
});

afterEach(() => { vi.unstubAllGlobals(); });

it("gives the chapter-wide pack priority but allows progress if it stalls", async () => {
  vi.useFakeTimers();
  const frames = new ScrubFrames(products.kidman);
  const fetchPack = vi.fn(() => new Promise<Response>(() => {}));
  vi.stubGlobal("fetch", fetchPack);
  try {
    frames.request(0, 4 / 59, 1, vi.fn());
    await vi.advanceTimersByTimeAsync(500);
    expect(fetchPack).toHaveBeenCalledTimes(1);
    expect(fetchPack).toHaveBeenCalledWith("/kidman-flow/0-hd-0.bin", expect.anything());
    await vi.advanceTimersByTimeAsync(1000);
    expect(fetchPack).toHaveBeenCalledWith("/kidman-flow/0-hd-1.bin", expect.anything());
  } finally {
    frames.dispose();
    vi.useRealTimers();
  }
});

it("shows an intermediate HD pose while waiting for the precise frame", async () => {
  const frames = new ScrubFrames(products.kidman);
  const paint = vi.fn();
  const { promise, resolve } = Promise.withResolvers<void>();
  vi.stubGlobal("fetch", async (url: string) => {
    if (!url.endsWith("-hd-0.bin")) await promise;
    return new Response(pack());
  });
  vi.stubGlobal("createImageBitmap", async () => ({ width, height: width, close: vi.fn() }));
  frames.request(0, 1 / 59, 1, paint);
  frames.request(0, 17 / 59, 1, paint);
  await vi.waitFor(() => expect(paint.mock.calls.map((call) => call[1])).toEqual([15]));
  resolve();
  await vi.waitFor(() => expect(paint.mock.calls.map((call) => call[1])).toEqual([15, 17]));
  frames.dispose();
});

it("advances during slow decodes, drops stale work after reversal and releases bitmaps", async () => {
  const frames = new ScrubFrames(products.kidman);
  const paint = vi.fn();
  const request = (n: number) => frames.request(0, n / 59, 1, paint);
  const pending = new Map<number, () => void>();
  const close = vi.fn();
  const finish = async (n: number) => {
    await vi.waitFor(() => expect(pending.has(n)).toBe(true));
    pending.get(n)!();
    pending.delete(n);
    await new Promise((resolve) => setTimeout(resolve, 0));
  };
  vi.stubGlobal("fetch", async (url: string) => {
    const page = Number(url.split("-").pop()!.split(".")[0]);
    const poses = Array.from({ length: 60 }, (_, i) => i);
    const ordered = [...poses.filter((n) => n % 5 === 0), ...poses.filter((n) => n % 5 !== 0)];
    return new Response(pack(ordered.slice(page * 12, page * 12 + 12)));
  });
  vi.stubGlobal("createImageBitmap", async (blob: Blob) => {
    const n = Number(await blob.text());
    await new Promise<void>((resolve) => pending.set(n, resolve));
    return { width, height: width, close };
  });

  request(4);
  await vi.waitFor(() => expect([...pending.keys()].sort()).toEqual([4, 5]));
  request(7);
  await finish(5);
  await finish(4);
  await finish(7);
  expect(paint.mock.calls.map((call) => call[1])).toEqual([5, 7]);
  request(2);
  await finish(8);
  await finish(9);
  await finish(2);
  expect(paint.mock.calls.map((call) => call[1])).toEqual([5, 7, 2]);
  frames.dispose();
  await finish(1);
  await finish(0);
  expect(close).toHaveBeenCalledTimes(8);
  expect(paint).toHaveBeenCalledTimes(3);
});

it("never substitutes low-resolution media, even on a failed or cancelled request", async () => {
  const frames = new ScrubFrames(products.kidman);
  const paint = vi.fn();
  const close = vi.fn();
  vi.stubGlobal("fetch", async (url: string) => url.endsWith("-0.bin") ? new Response(pack()) : new Response(null, { status: 404 }));
  vi.stubGlobal("createImageBitmap", async () => ({ width: 528, height: 528, close }));
  frames.request(0, 0, 1, paint);
  frames.cancel();
  await vi.waitFor(() => expect(close).toHaveBeenCalled());
  expect(paint).not.toHaveBeenCalled();
  frames.request(0, 0, 1, paint);
  expect(paint).toHaveBeenCalledWith(null, 0);
  frames.request(0, 1, 1, paint);
  await vi.waitFor(() => expect(paint).toHaveBeenCalledWith(null, 59));
  frames.dispose();
});
