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

// EntryUpdate applies only fields included in the PUT. In particular, keep explicit
// nulls (clearing an answer) separate from missing fields (another tab's edits).
function changedFields(payload: EntryCreate, baseline: PayloadPatch): PayloadPatch {
  return Object.fromEntries(
    Object.entries(payload).filter(
      ([field, value]) =>
        field !== 'date' && JSON.stringify(value) !== JSON.stringify(baseline[field as keyof EntryCreate]),
    ),
  )
}

class UnconfirmedAnswers extends Error {}

// An older API can accept the rest of the day and silently ignore these fields.
// Keep unconfirmed answers dirty without replaying the other fields on retry.
function acknowledgedDraft(
  payload: EntryCreate,
  sent: PayloadPatch,
  previous: PayloadPatch,
  entry: Entry,
) {
  const confirmed = { ...payload }
  for (const field of ['flare', 'meals_complete'] as const) {
    // Null on a blank day is a default. Clearing an existing Yes or No needs an explicit null back.
    if (sent[field] === undefined || (sent[field] === null && previous[field] == null)) continue
    confirmed[field] = entry?.[field] === undefined ? previous[field] ?? null : entry[field]
  }
  return JSON.stringify(confirmed)
}

function retryable(error: unknown) {
  if (error instanceof UnconfirmedAnswers) return false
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
  let created = false
  let saved: string | null = null
  let pending: EntryCreate | null = null
  let inFlight: Promise<void> | null = null
  let useKeepalive = false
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
    if (conflict || lastFailed === saved || (!lastFailed && state.status !== 'saving')) return
    lastFailed = null
    attempts = 0
    publish({ status: state.lastSavedAt === null ? 'idle' : 'saved', errorMessage: null })
  }

  function stage(payload: EntryCreate | null, enabled: boolean, existing: boolean) {
    if (existing) created = true
    const serialized = JSON.stringify(payload)
    const same = serialized === JSON.stringify(pending)
    pending = payload
    if (same && lastFailed && timer !== null) return
    cancelTimer()
    if (!payload || conflict) return
    // Initial hydration and defaults can be used by photo-first creation, but
    // aren't an edit. Undo may also restore the baseline before debounce expires.
    if (!enabled) saved = serialized
    if (!enabled || serialized === saved || inFlight) {
      if (!inFlight && serialized === saved) settleUndo()
      return
    }
    if (state.status === 'saved') publish({ status: 'saving' })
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
      const previous: PayloadPatch = created && saved ? JSON.parse(saved) : {}
      const changes = created ? changedFields(payload, previous) : null
      if (changes && !Object.keys(changes).length) return settleUndo()
      cancelTimer()
      publish({ status: 'saving', errorMessage: null })
      try {
        const send = useKeepalive ? writeOnPageHide : write
        const entry = await send(changes ? { method: 'PUT', data: changes } : { method: 'POST', data: payload })
        assertCurrent()
        created = true
        saved = acknowledgedDraft(payload, changes ?? payload, previous, entry)
        // Even a partial response confirms the day exists. Cache the server's
        // row, keeping any unconfirmed answers only in the pending draft.
        if (owner) client.setQueryData(key, entry)
        for (const list of ['entries', 'weather', 'enriched'])
          void client.invalidateQueries({ queryKey: [list] })
        void invalidateSignals(client)
        if (saved !== serialized) {
          throw new UnconfirmedAnswers('Some answers weren’t saved. Keep this day open and try again later.')
        }
        attempts = 0
        lastFailed = null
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
        if (!conflict && serialized !== saved && JSON.stringify(pending) === saved) {
          settleUndo()
          throw error
        }
        const again = retryable(error) && attempts < MAX_RETRY_ATTEMPTS && listeners.size > 0
        publish({
          status: again ? 'saving' : 'error',
          conflict: !!conflict,
          errorMessage: conflict
            ? 'This day changed elsewhere. Reload before editing again.'
            : error instanceof UnconfirmedAnswers
              ? error.message
              : getErrorDetail(error, 'Could not save your check-in.'),
        })
        if (again) schedule(Math.min(BACKOFF_BASE_MS * 2 ** (attempts - 1), 30_000))
        // Meal uploads must stop immediately, even when the day will retry later.
        throw error
      }
      // A newer edit (including undo) arrived during the request. Drain it now,
      // with no second debounce and no window in which a meal can start early.
      if (JSON.stringify(pending) === serialized) {
        publish({ status: 'saved', lastSavedAt: Date.now(), errorMessage: null })
        return
      }
    }
  }

  function save() {
    cancelTimer()
    if (conflict) return Promise.reject(conflict)
    if (inFlight) return inFlight
    if (current() && created && JSON.stringify(pending) === saved) return Promise.resolve()
    inFlight = drain().finally(() => {
      useKeepalive = false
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
    if (serialized === saved || (!listeners.size && serialized === lastFailed)) return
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
    created = true
    conflict = null
    lastFailed = null
    attempts = 0
    publish({ status: 'saving', errorMessage: null, conflict: false })
    await save()
    assertCurrent()
  }

  // A page can resume from the back/forward cache. Keep the same acknowledgement
  // and session checks, even when the browser sends the request on page exit.
  async function writeOnPageHide({ method, data }: EntryWrite): Promise<Entry> {
    const response = await fetch(method === 'POST' ? '/api/v1/entries' : '/api/v1/entries/' + date, {
      method,
      headers: { ...apiRequestHeaders(), 'Content-Type': 'application/json' },
      credentials: 'include',
      keepalive: true,
      body: JSON.stringify(data),
    })
    if (!response.ok) throw new ApiError(await response.text(), response.status)
    return response.json()
  }

  function flushBeacon(patch?: PayloadPatch) {
    applyPatch(patch)
    if (!pending || conflict || !current()) return
    if (!inFlight && JSON.stringify(pending) === saved) return
    // Keep page-exit edits on the same queue. An overlapping PUT can finish
    // before the earlier request and leave the server with the older answer.
    useKeepalive = true
    backgroundSave()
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
