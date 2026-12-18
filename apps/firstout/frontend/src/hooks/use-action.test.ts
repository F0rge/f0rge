import { beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "@/lib/api";
import { apiMessage, useAction } from "./use-action";

// The test environment has no DOM, so React's two hooks are stood in for: this records the order of state changes.
const log: string[] = [];
vi.mock("react", async (original) => ({
  ...(await original<typeof import("react")>()),
  useState: (initial: unknown) => [initial, (value: unknown) => log.push(`busy ${JSON.stringify(value)}`)],
  useRef: (current: unknown) => ({ current }),
}));
const setError = (message: string | null) => void log.push(`error ${message}`);
const succeed = async () => void log.push("task");
const fail = (error: unknown) => async () => { throw error; };

describe("useAction", () => {
  beforeEach(() => { log.length = 0; });

  it("is busy and clears the old message while the task runs", async () => {
    await useAction(setError)[1](succeed, "Failed.", "row-1");
    expect(log).toEqual(['busy "row-1"', "error null", "task", "busy null"]);
  });

  it("shows the thrown message, or the fallback when there is none", async () => {
    const [, run] = useAction(setError);
    await run(fail(new Error("No stock.")), "Failed.");
    await run(fail("odd"), "Failed.");
    await run(fail(new TypeError("internals")), apiMessage("Failed."));
    await run(fail(new ApiError(409, "Locked.")), apiMessage("Failed."));
    expect(log.filter((entry) => entry.startsWith("error ") && entry !== "error null"))
      .toEqual(["error No stock.", "error Failed.", "error Failed.", "error Locked."]);
  });

  it("throws on without a failure message, no longer busy", async () => {
    await expect(useAction(setError)[1](fail(new Error("No stock.")))).rejects.toThrow("No stock.");
    expect(log).toEqual(['busy ""', "error null", "busy null"]);
  });

  it("leaves the old message alone with keepError", async () => {
    await useAction(setError, { keepError: true })[1](succeed);
    expect(log).toEqual(['busy ""', "task", "busy null"]);
  });

  it.each([[true, 1], [false, 2]])("with once %s, runs %i of two calls made together", async (once, tasks) => {
    const [, run] = useAction(setError, { once });
    await Promise.all([run(succeed), run(succeed)]);
    expect(log.filter((entry) => entry === "task")).toHaveLength(tasks);
    await run(succeed);
    expect(log.filter((entry) => entry === "task")).toHaveLength(tasks + 1);
  });
});
