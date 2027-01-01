import { QueryClient } from '@tanstack/react-query'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { apiRequestHeaders, configureApi } from '@f0rge/ui/api'
import { createEntryAutosave } from '@/lib/hooks/use-autosave-entry'
import { bindAccount } from './auth'

afterEach(() => {
  configureApi({ requestHeaders: {} })
  vi.unstubAllGlobals()
})

describe('returning to an open check-in after reconnect', () => {
  it('detaches the original drafts before a different account can be adopted', async () => {
    const client = new QueryClient()
    const reload = vi.fn()
    const network = vi.fn()
    vi.stubGlobal('window', { location: { reload } })
    vi.stubGlobal('fetch', network)
    const date = '2026-03-16'
    const key = ['entry', date]
    expect(bindAccount(client, 'account-a')).toBe(true)
    client.setQueryData(key, null)
    client.setQueryData(['parked-meals', date], ['example'])
    const queue = createEntryAutosave(client, date, network)
    const detach = queue.subscribe(() => {})
    queue.stage({ date, notes: 'unsaved note', diet_risk: '', supplements: '', sick: false }, true, false)
    expect(bindAccount(client, 'account-b')).toBe(false)
    expect(apiRequestHeaders()['X-Marrow-Account']).toBe('account-a')
    expect(client.getQueryCache().getAll()).toHaveLength(0)
    expect(reload).toHaveBeenCalledOnce()
    queue.flushBeacon()
    queue.flush()
    await expect(queue.forceFlush()).rejects.toThrow('session changed')
    expect(network).not.toHaveBeenCalled()
    detach()
  })
})
