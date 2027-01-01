import { QueryClient } from '@tanstack/react-query'
import { ApiError } from '@f0rge/ui/api'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { Entry, EntryCreate } from '@/lib/api/types'
import { createEntryAutosave } from './use-autosave-entry'

const date = '2026-03-20'
const key = ['entry', date]
const baseline: EntryCreate = { date, overall: 3, sick: false, diet_risk: '', supplements: '', flare: true }
const changed: EntryCreate = { ...baseline, overall: 4 }
const row = { ...baseline, id: 12 } as Entry
const legacyRow = { ...row }
delete legacyRow.flare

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

  it('retries only the missing answer by PUT when an old API drops an explicit No on POST', async () => {
    const { queue, write } = setup()
    write.mockResolvedValueOnce({ ...legacyRow, overall: 4 })
    const draft = { ...changed, flare: false, meals_complete: null }
    queue.stage(draft, true, false)
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenCalledExactlyOnceWith({ method: 'POST', data: draft })
    expect(queue.snapshot()).toMatchObject({
      status: 'error',
      lastSavedAt: null,
      conflict: false,
      errorMessage: expect.stringMatching(/answers.*try again/i),
    })

    write.mockResolvedValueOnce({ ...row, overall: 4, flare: false })
    queue.retry()
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenCalledTimes(2)
    expect(write).toHaveBeenLastCalledWith({ method: 'PUT', data: { flare: false } })
    expect(queue.snapshot()).toMatchObject({ status: 'saved', errorMessage: null })
  })

  it('keeps a clear and a No missing from an old PUT response until each is acknowledged', async () => {
    const { queue, write } = setup(true)
    write.mockResolvedValueOnce({ ...legacyRow, overall: 4 })
    const answers = { flare: null, meals_complete: false }
    await expect(queue.forceFlush({ overall: 4, ...answers })).rejects.toThrow(/answers/)
    expect(queue.snapshot().status).toBe('error')

    write.mockResolvedValueOnce({ ...row, overall: 4, flare: null, meals_complete: true })
    await expect(queue.forceFlush()).rejects.toThrow(/answers/)
    expect(write).toHaveBeenLastCalledWith({ method: 'PUT', data: answers })

    write.mockResolvedValueOnce({ ...row, overall: 4, ...answers })
    await queue.forceFlush()
    expect(write).toHaveBeenLastCalledWith({ method: 'PUT', data: { meals_complete: false } })
    expect(queue.snapshot().status).toBe('saved')
  })

  it('stops showing Saved as soon as a recorded No is cleared and requires confirmation', async () => {
    const { queue, write } = setup(true)
    const answered = { ...baseline, flare: false }
    write.mockResolvedValueOnce({ ...row, flare: false }).mockResolvedValueOnce(legacyRow)
    await queue.forceFlush({ flare: false })
    expect(queue.snapshot().status).toBe('saved')
    queue.stage({ ...baseline, flare: null }, true, true)
    expect(queue.snapshot().status).not.toBe('saved')
    queue.stage(answered, true, true)
    expect(queue.snapshot().status).toBe('saved')
    queue.stage({ ...baseline, flare: null }, true, true)
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenLastCalledWith({ method: 'PUT', data: { flare: null } })
    expect(queue.snapshot().status).toBe('error')
  })

  it('accepts legacy responses for days without answers and for unrelated partial edits', async () => {
    const { queue, write } = setup()
    write.mockResolvedValue(legacyRow)
    await queue.forceFlush({ flare: null, meals_complete: null })
    expect(queue.snapshot().status).toBe('saved')

    const existing = setup(true)
    existing.write.mockResolvedValueOnce({ ...legacyRow, overall: 4 })
    await existing.queue.forceFlush({ overall: 4 })
    expect(existing.write).toHaveBeenCalledExactlyOnceWith({ method: 'PUT', data: { overall: 4 } })
    expect(existing.queue.snapshot().status).toBe('saved')
  })

  it('shares the pending POST and immediately drains a later edit exactly once before allowing uploads', async () => {
    const { queue, write } = setup()
    const first = deferred()
    const followup = deferred()
    const statuses: string[] = []
    queue.subscribe(() => statuses.push(queue.snapshot().status))
    write.mockReturnValueOnce(first.promise).mockReturnValueOnce(followup.promise)
    const saving = queue.forceFlush()
    const ready = queue.forceFlush()
    expect(ready).toBe(saving)
    const upload = vi.fn()
    const uploaded = ready.then(upload)
    queue.stage({ ...changed, meals_complete: false }, true, false)
    await vi.advanceTimersByTimeAsync(15)
    expect(upload).not.toHaveBeenCalled()
    first.resolve(row)
    await vi.advanceTimersByTimeAsync(1)
    expect(upload).not.toHaveBeenCalled()
    expect(statuses).not.toContain('saved')
    expect(write.mock.calls).toEqual([
      [{ method: 'POST', data: baseline }],
      [{ method: 'PUT', data: { overall: 4, meals_complete: false } }],
    ])
    followup.resolve({ ...row, overall: 4, meals_complete: false })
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
    write.mockResolvedValueOnce({ ...row, flare: null })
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
    const keepalive = vi.fn().mockResolvedValue(Response.json({ ...row, overall: 4 }))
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

  it('waits for the active PUT before sending pagehide edits and checking the response', async () => {
    const { queue, write } = setup(true)
    const first = deferred()
    write.mockReturnValueOnce(first.promise)
    const keepalive = vi.fn().mockResolvedValue(Response.json(legacyRow))
    vi.stubGlobal('fetch', keepalive)
    const saving = queue.forceFlush({ flare: false })
    queue.flushBeacon({ overall: 4, flare: true })
    expect(keepalive).not.toHaveBeenCalled()
    first.resolve({ ...row, flare: false })
    await expect(saving).rejects.toThrow(/answers/)
    expect(keepalive).toHaveBeenCalledExactlyOnceWith(
      '/api/v1/entries/' + date,
      expect.objectContaining({
        method: 'PUT',
        keepalive: true,
        body: JSON.stringify({ overall: 4, flare: true }),
      }),
    )
    expect(write).toHaveBeenCalledOnce()
    expect(queue.snapshot().status).toBe('error')
  })

  it.each(['flare', 'meals_complete'] as const)('saves a pagehide clear of %s after the earlier edit', async (field) => {
    const { queue, write, client } = setup(true)
    const first = deferred()
    let remote = { ...row, [field]: null }
    queue.stage({ ...baseline, [field]: null }, false, true)
    write.mockImplementationOnce(async () => (remote = await first.promise))
    const keepalive = vi.fn(async (_url: string, init: RequestInit) => {
      remote = { ...remote, ...JSON.parse(String(init.body)) }
      return Response.json(remote)
    })
    vi.stubGlobal('fetch', keepalive)
    const saving = queue.forceFlush({ [field]: false })
    queue.flushBeacon({ [field]: null })
    queue.flushBeacon()
    first.resolve({ ...row, [field]: false })
    await saving
    expect(keepalive).toHaveBeenCalledTimes(1)
    expect(remote[field]).toBeNull()
    expect(client.getQueryData(key)).toEqual(remote)
    expect(queue.snapshot().status).toBe('saved')
  })

  it('caches a partially accepted creation so undo and reopening use the existing day', async () => {
    const { queue, client, write, detach } = setup()
    queue.stage({ ...baseline, flare: null }, false, false)
    write.mockResolvedValueOnce(legacyRow)
    await expect(queue.forceFlush({ flare: false })).rejects.toThrow(/answers/)
    expect(client.getQueryData(key)).toEqual(legacyRow)
    queue.stage({ ...baseline, flare: null }, true, true)
    detach()
    queue.flush()

    const reopened = createEntryAutosave(client, date, write)
    reopened.stage({ ...baseline, flare: null }, false, !!client.getQueryData(key))
    await reopened.forceFlush({ overall: 4 })
    expect(write).toHaveBeenCalledTimes(2)
    expect(write).toHaveBeenLastCalledWith({ method: 'PUT', data: { overall: 4 } })
  })

  it.each([
    { existing: false, method: 'POST' },
    { existing: true, method: 'PUT' },
  ])('checks the pagehide $method before treating an answer as saved', async ({ existing, method }) => {
    const { queue, write } = setup(existing)
    const keepalive = vi.fn().mockResolvedValue(Response.json(legacyRow))
    vi.stubGlobal('fetch', keepalive)
    queue.stage({ ...baseline, flare: false }, true, existing)
    queue.flushBeacon()
    queue.flushBeacon()
    expect(keepalive).toHaveBeenCalledExactlyOnceWith(
      existing ? '/api/v1/entries/' + date : '/api/v1/entries',
      expect.objectContaining({ method, keepalive: true }),
    )
    await expect(queue.forceFlush()).rejects.toThrow(/answers/)
    expect(queue.snapshot().status).toBe('error')
    expect(write).not.toHaveBeenCalled()

    write.mockResolvedValueOnce({ ...row, flare: false })
    queue.retry()
    await vi.runAllTimersAsync()
    expect(write).toHaveBeenCalledExactlyOnceWith({ method: 'PUT', data: { flare: false } })
    expect(queue.snapshot().status).toBe('saved')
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

  it('discards a late pagehide response after another session opens the same date', async () => {
    const { queue, write, client } = setup()
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(Response.json(legacyRow)))
    queue.flushBeacon({ flare: false })
    const saving = queue.forceFlush()
    client.clear()
    client.setQueryData(key, { id: 45 })
    await expect(saving).rejects.toThrow('session changed')
    await vi.runAllTimersAsync()
    expect(client.getQueryData(key)).toEqual({ id: 45 })
    expect(write).not.toHaveBeenCalled()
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
