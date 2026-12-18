import { useRef, useState } from "react";

import { ApiError } from "@/lib/api";

/**
 * The busy state and failure message of a save, delete or other action. `run` marks it busy, clears the old
 * message (unless `keepError`) and runs `task`; when that throws it shows `failed`, or what `failed` returns, and
 * without `failed` it throws on to the caller. `id` names the row or step that is busy. With `once`, a call made
 * while another runs is ignored.
 *
 * Not useMutation: that holds a write back while the browser is offline instead of failing it, and reports
 * `isPending` a timer tick after the click.
 */
export function useAction(setError: (message: string | null) => void, { once = false, keepError = false } = {}) {
  const [busyId, setBusyId] = useState<string | null>(null);
  const running = useRef(false);

  async function run(task: () => Promise<unknown>, failed?: string | ((error: unknown) => string | null), id = "") {
    if (once && running.current) return;
    running.current = true;
    setBusyId(id);
    if (!keepError) setError(null);
    try {
      await task();
    } catch (error) {
      if (failed === undefined) throw error;
      setError(typeof failed === "function" ? failed(error) : error instanceof Error ? error.message : failed);
    } finally {
      running.current = false;
      setBusyId(null);
    }
  }

  return [busyId !== null, run, busyId] as const;
}

/** The server's own message; `fallback` for anything else that went wrong. */
export const apiMessage = (fallback: string) => (error: unknown) => (error instanceof ApiError ? error.message : fallback);
