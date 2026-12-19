import { useRef, useState } from "react";

import { ApiError } from "@/lib/api";

/**
 * The busy state and failure message of a save, delete or other action. `run` marks it busy, clears the old
 * message (unless `keepError`) and runs `task`; when that throws it shows `failed`, or what `failed` returns
 * (null shows nothing). Pass null for `failed` to throw on to the caller. `id` names the row or step that is
 * busy. With `once`, a call made while another runs is ignored.
 *
 * Not useMutation: its `isPending` renders a timer tick after the click (TanStack Query batches its notifications
 * in a setTimeout), which leaves a save button pressable a little longer.
 */
export function useAction(setError: (message: string | null) => void, { once = false, keepError = false } = {}) {
  const [busyId, setBusyId] = useState<string | null>(null);
  const running = useRef(false);

  async function run(task: () => Promise<unknown>, failed: string | ((error: unknown) => string | null) | null, id = "") {
    if (once && running.current) return;
    running.current = true;
    setBusyId(id);
    if (!keepError) setError(null);
    try {
      await task();
    } catch (error) {
      if (failed === null) throw error;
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
