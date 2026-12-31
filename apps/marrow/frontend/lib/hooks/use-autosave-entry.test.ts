import { QueryClient } from '@tanstack/react-query'
import { ApiError } from '@f0rge/ui/api'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Entry, EntryCreate } from '@/lib/api/types'
import { createEntryAutosave, recordBeaconCreateLocalState } from './use-autosave-entry'

describe('recordBeaconCreateLocalState', () => {
  it('marks the entry created and baselines serialized payload after beacon POST', () => {
    const entryCreatedRef = { current: false }
    const lastSerializedRef = { current: null as string | null }
    const serialized = '{"entry_date":"2025-09-22","wellbeing":3}'

    recordBeaconCreateLocalState(entryCreatedRef, lastSerializedRef, serialized)

    expect(entryCreatedRef.current).toBe(true)
    expect(lastSerializedRef.current).toBe(serialized)
  })
})

const date = '2026-03-20'
const key = ['entry', date]
const baseline: EntryCreate = { date, overall: 3, sick: false, diet_risk: '', supplements: '', flare: true }
const changed: EntryCreate = { ...baseline, overall: 4 }
const row = { ...baseline, id: 12 } as Entry

function deferred() {
  let resolve!: (value: Entry) => void
  let reject!: (error: Error) => void
  const promise = new Promise<Entry>((yes, no) => {
    resolve = yes
    reject = no
  })
  return { promise, resolve, reject }
}

function setup(existing = false) {
  const client = new QueryClient()
  client.setQueryData(key, existing ? row : null)
  const write = vi.fn<Parameters<typeof createEntryAutosave>[2]>().mockResolvedValue(row)
  const queue = createEntryAutosave(client, date, write)
  const detach = queue.subscribe(() => {})
  queue.stage(baseline, false, existing)
  return { queue, write, detach, client }
}

describe('daily autosave ordering', () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })
  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })

  it('shares the pending POST and immediately drains a later edit exactly once before allowing uploads', async () => {
    const { queue, write } = setup()
    const first = deferred()
    const followup = deferred()
    write.mockReturnValueOnce(first.promise).mockReturnValueOnce(followup.promise)
    const saving = queue.forceFlush()
    const ready = queue.forceFlush()
    expect(ready).toBe(saving)
    const upload = vi.fn()
    const uploaded = ready.then(upload)
    queue.stage(changed, true, false)
    await vi.advanceTimersByTimeAsync(15)
    expect(upload).not.toHaveBeenCalled()
    first.resolve(row)
    await vi.advanceTimersByTimeAsync(1)
    expect(upload).not.toHaveBeenCalled()
    expect(write.mock.calls).toEqual([
      [{ method: 'POST', data: baseline }],
      [{ method: 'PUT', data: { overall: 4 } }],
    ])
    followup.resolve({ ...row, overall: 4 })
    await uploaded
    await vi.advanceTimersByTimeAsync(1_000)
    expect(upload).toHaveBeenCalledOnce()
    expect(write).toHaveBeenCalledTimes(2)
  })

  it('rejects all waiting meal saves on 403 and never repeats the forbidden request', async () => {
    const { queue, write } = setup()
    const error = new ApiError('Forbidden', 403)
    write.mockRejectedValueOnce(error)
    const attempts = [queue.forceFlush(), queue.forceFlush()]
    for (const attempt of attempts) await expect(attempt).rejects.toBe(error)
    await vi.runAllTimersAsync()
    expect(queue.snapshot().status).toBe('error')
    expect(write).toHaveBeenCalledOnce()
  })

  it('blocks further writes after a creation conflict, even if a refetch finds the other day', async () => {
    const { queue, write } = setup()
    const error = new ApiError('Exists', 409)
    write.mockRejectedValueOnce(error)
    await expect(queue.forceFlush()).rejects.toBe(error)
    expect(queue.snapshot()).toMatchObject({
      status: 'error',
      conflict: true,
      errorMessage: expect.stringMatching(/Reload/),
    })
    queue.stage(changed, true, true)
    queue.retry()
    queue.flush()
    queue.flushBeacon()
    await expect(queue.forceFlush()).rejects.toBe(error)
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenCalledOnce()
  })

  it('only merges edited fields into a concurrent day after an explicit choice', async () => {
    const { queue, write } = setup()
    const conflict = new ApiError('Exists', 409)
    write.mockRejectedValueOnce(conflict)
    queue.stage(changed, true, false)
    await expect(queue.forceFlush()).rejects.toBe(conflict)
    expect(write).toHaveBeenCalledOnce()
    await queue.keepChanges()
    expect(write).toHaveBeenLastCalledWith({ method: 'PUT', data: { overall: 4 } })
    expect(queue.snapshot()).toMatchObject({ status: 'saved', conflict: false })
  })

  it('skips unchanged days and sends only edited fields, including explicit clears', async () => {
    const { queue, write } = setup(true)
    await queue.forceFlush()
    queue.stage(changed, true, true)
    queue.stage(baseline, true, true)
    queue.flush()
    await vi.advanceTimersByTimeAsync(600)
    expect(write).not.toHaveBeenCalled()
    await queue.forceFlush({ flare: null })
    expect(write).toHaveBeenCalledExactlyOnceWith({ method: 'PUT', data: { flare: null } })
  })

  it('persists undo during an in-flight update without replaying the other fields', async () => {
    const { queue, write } = setup(true)
    const first = deferred()
    write.mockReturnValueOnce(first.promise)
    queue.stage(changed, true, true)
    const saving = queue.forceFlush()
    queue.stage(baseline, true, true)
    first.resolve({ ...row, overall: 4 })
    await saving
    expect(write.mock.calls).toEqual([
      [{ method: 'PUT', data: { overall: 4 } }],
      [{ method: 'PUT', data: { overall: 3 } }],
    ])
  })

  it('backs off transient failures five times at most and permits explicit retry', async () => {
    const { queue, write } = setup(true)
    const unavailable = new ApiError('Offline', 503)
    write.mockRejectedValue(unavailable)
    queue.stage(changed, true, true)
    await vi.advanceTimersByTimeAsync(499)
    expect(write).not.toHaveBeenCalled()
    await vi.advanceTimersByTimeAsync(1)
    expect(write).toHaveBeenCalledOnce()
    await vi.advanceTimersByTimeAsync(999)
    expect(write).toHaveBeenCalledOnce()
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenCalledTimes(5)
    expect(queue.snapshot().status).toBe('error')
    write.mockResolvedValue(row)
    queue.retry()
    await vi.runAllTimersAsync()
    expect(queue.snapshot().status).toBe('saved')
    expect(write).toHaveBeenCalledTimes(6)
  })

  it('cancels the backoff and the saving indicator when undo restores a saved value', async () => {
    const { queue, write } = setup(true)
    write.mockRejectedValueOnce(new Error('Offline'))
    queue.stage(changed, true, true)
    await vi.advanceTimersByTimeAsync(500)
    queue.stage(baseline, true, true)
    await vi.runAllTimersAsync()
    expect(queue.snapshot()).toMatchObject({ status: 'idle', errorMessage: null })
    expect(write).toHaveBeenCalledOnce()
  })

  it('does not drop an edit immediately after a clean forced flush', async () => {
    const { queue, write } = setup(true)
    await Promise.all([queue.forceFlush(), queue.forceFlush({ overall: 5 })])
    expect(write).toHaveBeenCalledExactlyOnceWith({ method: 'PUT', data: { overall: 5 } })
  })

  it('never retries a save that was already backing off when the day closed', async () => {
    const { queue, write, detach } = setup(true)
    write.mockRejectedValueOnce(new Error('Offline'))
    queue.stage(changed, true, true)
    await vi.advanceTimersByTimeAsync(500)
    detach()
    queue.flush()
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenCalledOnce()
  })

  it('flushes pending navigation edits once and never retries a detached failure', async () => {
    const { queue, write, detach } = setup(true)
    write.mockRejectedValue(new Error('Network failed'))
    queue.stage(changed, true, true)
    detach()
    queue.flush()
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenCalledExactlyOnceWith({ method: 'PUT', data: { overall: 4 } })
  })

  it('does not start a detached retry when a pending create fails after unmount', async () => {
    const { queue, write, detach } = setup()
    const first = deferred()
    write.mockReturnValueOnce(first.promise)
    const saving = queue.forceFlush()
    detach()
    queue.flush()
    first.reject(new ApiError('Unavailable', 503))
    await expect(saving).rejects.toMatchObject({ status: 503 })
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenCalledOnce()
  })

  it('sends only changed fields on pagehide and skips duplicate unmount writes', async () => {
    const { queue, write, detach } = setup(true)
    const keepalive = vi.fn().mockResolvedValue(new Response())
    vi.stubGlobal('fetch', keepalive)
    queue.stage(changed, true, true)
    queue.flushBeacon()
    detach()
    queue.flush()
    await vi.runAllTimersAsync()
    expect(keepalive).toHaveBeenCalledExactlyOnceWith(
      '/api/v1/entries/' + date,
      expect.objectContaining({ method: 'PUT', keepalive: true, body: JSON.stringify({ overall: 4 }) }),
    )
    expect(write).not.toHaveBeenCalled()
  })

  it('cannot leave behind a late result after logout clears the cache', async () => {
    const { queue, write, client } = setup()
    const first = deferred()
    write.mockReturnValueOnce(first.promise)
    const saving = queue.forceFlush()
    client.clear()
    first.resolve(row)
    await expect(saving).rejects.toThrow('session changed')
    expect(client.getQueryData(key)).toBeUndefined()
  })

  it('does not replace another session’s cache or send drift edits after logout', async () => {
    const { queue, write, client } = setup()
    const first = deferred()
    write.mockReturnValueOnce(first.promise)
    const saving = queue.forceFlush()
    queue.stage(changed, true, false)
    client.clear()
    client.setQueryData(key, { id: 45 })
    first.resolve(row)
    await expect(saving).rejects.toThrow('session changed')
    queue.flush()
    queue.flushBeacon()
    await vi.runAllTimersAsync()
    expect(client.getQueryData(key)).toEqual({ id: 45 })
    expect(write).toHaveBeenCalledOnce()
  })
})
