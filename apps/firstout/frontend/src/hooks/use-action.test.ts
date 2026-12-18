import { beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "@/lib/api";
import { apiMessage, useAction } from "./use-action";

// The test environment has no DOM, so React's two hooks are stood in for by cells that keep their value between renders.
let cells: unknown[] = [];
let next = 0;
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (initial: unknown) => {
    const at = next++;
    if (!(at in cells)) cells[at] = initial;
    return [cells[at], (value: unknown) => { cells[at] = value; log.push(`busy ${JSON.stringify(value)}`); }];
  },
  useRef: (current: unknown) => (cells[next++] ??= { current }),
}));
const log: string[] = [];
const setError = (message: string | null) => void log.push(`error ${message}`);
const succeed = async () => void log.push("task");
const fail = (error: unknown) => async () => { throw error; };
const rewind = () => { next = 0; };
const useRender = (options?: { once?: boolean; keepError?: boolean }) => { rewind(); return useAction(setError, options); };
const tasks = () => log.filter((entry) => entry === "task").length;

describe("useAction", () => {
  beforeEach(() => { log.length = 0; cells = []; });

  it("is busy and clears the old message while the task runs", async () => {
    let during: unknown;
    const [, run] = useRender();
    await run(async () => { await succeed(); const [busy, , id] = useRender(); during = [busy, id]; }, "Failed.", "row-1");
    expect(log).toEqual(['busy "row-1"', "error null", "task", "busy null"]);
    expect(during).toEqual([true, "row-1"]);
    const [busy, , id] = useRender();
    expect([busy, id]).toEqual([false, null]);
  });

  it("is busy without an id, and no longer busy after a failure", async () => {
    let during: unknown;
    await useRender()[1](async () => { during = useRender()[0]; throw new Error("No stock."); }, "Failed.");
    expect(during).toBe(true);
    expect(useRender()[0]).toBe(false);
  });

  it("shows the thrown message, or the fallback when there is none", async () => {
    const [, run] = useRender();
    await run(fail(new Error("No stock.")), "Failed.");
    await run(fail("odd"), "Failed.");
    await run(fail(new TypeError("internals")), apiMessage("Failed."));
    await run(fail(new ApiError(409, "Locked.")), apiMessage("Failed."));
    expect(log.filter((entry) => entry.startsWith("error ") && entry !== "error null"))
      .toEqual(["error No stock.", "error Failed.", "error Failed.", "error Locked."]);
  });

  it("shows no message when the failure function returns null", async () => {
    const seen = vi.fn(() => null);
    await useRender()[1](fail(new Error("Sold in pairs.")), seen);
    expect(seen).toHaveBeenCalledOnce();
    expect(log).toEqual(['busy ""', "error null", "error null", "busy null"]);
  });

  it("throws on when the failure is null, no longer busy", async () => {
    await expect(useRender()[1](fail(new Error("No stock.")), null)).rejects.toThrow("No stock.");
    expect(log).toEqual(['busy ""', "error null", "busy null"]);
  });

  it("leaves the old message alone with keepError", async () => {
    await useRender({ keepError: true })[1](succeed, null);
    expect(log).toEqual(['busy ""', "task", "busy null"]);
  });

  it.each([[true, 1], [false, 2]])("with once %s, runs %i of two calls made together", async (once, expected) => {
    const [, run] = useRender({ once });
    await Promise.all([run(succeed, null), run(succeed, null)]);
    expect(tasks()).toBe(expected);
    await run(succeed, null);
    expect(tasks()).toBe(expected + 1);
  });

  it("with once, takes a new call after a failure", async () => {
    const [, run] = useRender({ once: true });
    await run(fail(new Error("No stock.")), "Failed.");
    await run(succeed, "Failed.");
    expect(tasks()).toBe(1);
  });
});
