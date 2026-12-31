'use client'

import { useEffect, useMemo, useSyncExternalStore } from 'react'
import { type QueryClient, useQueryClient, useMutation } from '@tanstack/react-query'
import { apiPost, apiPut, ApiError, getErrorDetail, apiRequestHeaders } from '@f0rge/ui/api'
import type { Entry, EntryCreate } from '@/lib/api/types'
import { invalidateSignals } from '@/lib/api/hooks/signals'

export type AutosaveStatus = 'idle' | 'saving' | 'saved' | 'error' | 'blocked'

export interface AutosaveState {
  status: AutosaveStatus
  lastSavedAt: number | null
  errorMessage: string | null
  conflict: boolean
}

interface UseAutosaveEntryArgs {
  date: string
  payload: EntryCreate | null
  enabled: boolean
  blocked: boolean
  hasExistingEntry: boolean
}

type PayloadPatch = Partial<EntryCreate>
type EntryWrite = { method: 'POST'; data: EntryCreate } | { method: 'PUT'; data: PayloadPatch }

interface UseAutosaveEntryReturn extends AutosaveState {
  flush: (patch?: PayloadPatch) => void
  forceFlush: (patch?: PayloadPatch) => Promise<void>
  retry: () => void
  keepChanges: () => Promise<void>
  flushBeacon: (patch?: PayloadPatch) => void
}

const DEBOUNCE_MS = 500
const MAX_RETRY_ATTEMPTS = 5
const BACKOFF_BASE_MS = 1000

/** Optimistic local state after a keepalive POST (same session must not POST again). */
export function recordBeaconCreateLocalState(
  entryCreatedRef: { current: boolean },
  lastSerializedRef: { current: string | null },
  serialized: string,
): void {
  entryCreatedRef.current = true
  lastSerializedRef.current = serialized
}

// EntryUpdate applies only fields included in the PUT. In particular, keep explicit
// nulls (clearing an answer) separate from missing fields (another tab's edits).
function changedFields(payload: EntryCreate, saved: string | null): PayloadPatch {
  const baseline: PayloadPatch = saved ? JSON.parse(saved) : {}
  return Object.fromEntries(
    Object.entries(payload).filter(
      ([field, value]) =>
        field !== 'date' && JSON.stringify(value) !== JSON.stringify(baseline[field as keyof EntryCreate]),
    ),
  )
}

function retryable(error: unknown) {
  return !(error instanceof ApiError) || error.status >= 500 || error.status === 408 || error.status === 429
}

/** One queue per mounted day. A forced flush and background autosave share the same write sequence. */
export function createEntryAutosave(
  client: QueryClient,
  date: string,
  write: (request: EntryWrite) => Promise<Entry>,
) {
  const key = ['entry', date]
  const currentQuery = () => client.getQueryCache().find({ queryKey: key, exact: true })
  const owner = currentQuery()
  // Signing out clears the cache. A new session can have the same date and a different Query.
  const current = () => currentQuery() === owner
  const created = { current: false }
  const saved = { current: null as string | null }
  let pending: EntryCreate | null = null
  let inFlight: Promise<void> | null = null
  let sending: string | null = null
  let conflict: ApiError | null = null
  let lastFailed: string | null = null
  let attempts = 0
  let timer: ReturnType<typeof setTimeout> | null = null
  let state: AutosaveState = { status: 'idle', lastSavedAt: null, errorMessage: null, conflict: false }
  const listeners = new Set<() => void>()

  function publish(patch: Partial<AutosaveState>) {
    state = { ...state, ...patch }
    listeners.forEach((notify) => notify())
  }

  function cancelTimer() {
    if (timer !== null) clearTimeout(timer)
    timer = null
  }

  function subscribe(notify: () => void) {
    listeners.add(notify)
    return () => {
      listeners.delete(notify)
      if (!listeners.size) cancelTimer()
    }
  }

  function schedule(delay: number) {
    cancelTimer()
    if (!listeners.size || conflict || !current()) return
    timer = setTimeout(backgroundSave, delay)
  }

  function settleUndo() {
    if (!lastFailed || conflict || lastFailed === saved.current) return
    lastFailed = null
    attempts = 0
    publish({ status: state.lastSavedAt === null ? 'idle' : 'saved', errorMessage: null })
  }

  function stage(payload: EntryCreate | null, enabled: boolean, existing: boolean) {
    if (existing) created.current = true
    const serialized = JSON.stringify(payload)
    const same = serialized === JSON.stringify(pending)
    pending = payload
    if (same && lastFailed && timer !== null) return
    cancelTimer()
    if (!payload || conflict) return
    // Initial hydration and defaults can be used by photo-first creation, but
    // aren't an edit. Undo may also restore the baseline before debounce expires.
    if (!enabled) saved.current = serialized
    if (!enabled || serialized === saved.current || inFlight) {
      if (!inFlight && serialized === saved.current) settleUndo()
      return
    }
    schedule(DEBOUNCE_MS)
  }

  function applyPatch(patch?: PayloadPatch) {
    if (patch && pending) pending = { ...pending, ...patch }
  }

  function assertCurrent() {
    if (!current()) throw new Error('Your session changed. Reload this day.')
  }

  async function drain() {
    while (pending) {
      assertCurrent()
      const payload = pending
      const serialized = JSON.stringify(payload)
      const changes = created.current ? changedFields(payload, saved.current) : null
      if (changes && !Object.keys(changes).length) return settleUndo()
      cancelTimer()
      sending = serialized
      publish({ status: 'saving', errorMessage: null })
      try {
        const entry = await write(
          changes ? { method: 'PUT', data: changes } : { method: 'POST', data: payload },
        )
        assertCurrent()
        created.current = true
        saved.current = serialized
        attempts = 0
        lastFailed = null
        if (owner) client.setQueryData(key, entry)
        for (const list of ['entries', 'weather', 'enriched'])
          void client.invalidateQueries({ queryKey: [list] })
        void invalidateSignals(client)
        publish({ status: 'saved', lastSavedAt: Date.now(), errorMessage: null })
      } catch (error) {
        if (!current()) throw error
        lastFailed = serialized
        attempts++
        if (error instanceof ApiError && error.status === 409) {
          conflict = error
          if (getErrorDetail(error, '') === 'Account changed. Reload Marrow.') {
            client.clear()
            window.location.reload()
            throw error
          }
        }
        if (!conflict && serialized !== saved.current && JSON.stringify(pending) === saved.current) {
          settleUndo()
          throw error
        }
        const again = retryable(error) && attempts < MAX_RETRY_ATTEMPTS && listeners.size > 0
        publish({
          status: again ? 'saving' : 'error',
          conflict: !!conflict,
          errorMessage: conflict
            ? 'This day changed elsewhere. Reload before editing again.'
            : getErrorDetail(error, 'Could not save your check-in.'),
        })
        if (again) schedule(Math.min(BACKOFF_BASE_MS * 2 ** (attempts - 1), 30_000))
        // Meal uploads must stop immediately, even when the day will retry later.
        throw error
      }
      // A newer edit (including undo) arrived during the request. Drain it now,
      // with no second debounce and no window in which a meal can start early.
      if (JSON.stringify(pending) === serialized) return
    }
  }

  function save() {
    cancelTimer()
    if (conflict) return Promise.reject(conflict)
    if (inFlight) return inFlight
    if (current() && created.current && JSON.stringify(pending) === saved.current) return Promise.resolve()
    inFlight = drain().finally(() => {
      sending = null
      inFlight = null
    })
    return inFlight
  }

  function backgroundSave() {
    // Background errors are surfaced through the status and manual retry control.
    void save().catch(() => {})
  }

  function flush(patch?: PayloadPatch) {
    applyPatch(patch)
    cancelTimer()
    if (!pending || conflict || !current() || inFlight) return
    const serialized = JSON.stringify(pending)
    if (serialized === saved.current || (!listeners.size && serialized === lastFailed)) return
    backgroundSave()
  }

  function forceFlush(patch?: PayloadPatch): Promise<void> {
    applyPatch(patch)
    if (!pending && !inFlight) return Promise.reject(new Error('Wait for this day to load before saving.'))
    return save()
  }

  function retry() {
    if (!listeners.size || conflict || inFlight) return
    attempts = 0
    backgroundSave()
  }

  async function keepChanges() {
    // A competing POST must never become an automatic full replacement. After
    // explicit confirmation, send just this tab's edits to the existing day.
    if (!conflict || !pending || !listeners.size) return
    assertCurrent()
    created.current = true
    conflict = null
    lastFailed = null
    attempts = 0
    publish({ status: 'saving', errorMessage: null, conflict: false })
    await save()
    assertCurrent()
  }

  function flushBeacon(patch?: PayloadPatch) {
    applyPatch(patch)
    if (!pending || conflict || !current()) return
    const serialized = JSON.stringify(pending)
    if (serialized === saved.current || serialized === sending) return
    cancelTimer()
    if (created.current) {
      const changes = changedFields(pending, saved.current)
      if (!Object.keys(changes).length) return
      void fetch('/api/v1/entries/' + date, {
        method: 'PUT',
        headers: { ...apiRequestHeaders(), 'Content-Type': 'application/json' },
        credentials: 'include',
        keepalive: true,
        body: JSON.stringify(changes),
      }).catch(() => {})
      saved.current = serialized
    } else if (!inFlight) {
      // sendBeacon cannot carry the initiating account header.
      void fetch('/api/v1/entries', {
        method: 'POST',
        headers: { ...apiRequestHeaders(), 'Content-Type': 'application/json' },
        credentials: 'include',
        keepalive: true,
        body: serialized,
      }).catch(() => {})
      recordBeaconCreateLocalState(created, saved, serialized)
    }
  }

  return { subscribe, snapshot: () => state, stage, flush, forceFlush, retry, keepChanges, flushBeacon }
}

export function useAutosaveEntry({
  date,
  payload,
  enabled,
  blocked,
  hasExistingEntry,
}: UseAutosaveEntryArgs): UseAutosaveEntryReturn {
  const client = useQueryClient()
  const { mutateAsync } = useMutation({
    mutationFn: (request: EntryWrite) =>
      (request.method === 'POST'
        ? apiPost('/entries', request.data)
        : apiPut('/entries/' + date, request.data)) as Promise<Entry>,
    networkMode: 'always',
    retry: false,
  })
  const queue = useMemo(() => createEntryAutosave(client, date, mutateAsync), [client, date, mutateAsync])
  const state = useSyncExternalStore(queue.subscribe, queue.snapshot, queue.snapshot)

  useEffect(() => {
    queue.stage(payload, enabled, hasExistingEntry)
  }, [queue, payload, enabled, hasExistingEntry])

  return {
    ...state,
    status: blocked ? 'blocked' : state.status,
    flush: queue.flush,
    forceFlush: queue.forceFlush,
    retry: queue.retry,
    keepChanges: queue.keepChanges,
    flushBeacon: queue.flushBeacon,
  }
}
