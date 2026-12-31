import { afterEach, describe, expect, it, vi } from 'vitest'
import { apiDelete, apiGet, apiPatch, apiPost, apiPostForm, apiPut, configureApi } from '../src/api/client'

describe('API request headers', () => {
  afterEach(() => {
    configureApi({ requestHeaders: {} })
    vi.unstubAllGlobals()
  })

  it('carries app preconditions on all requests and leaves multipart boundaries to the browser', async () => {
    const fetch = vi
      .fn<typeof globalThis.fetch>()
      .mockImplementation(async () => new Response(null, { status: 204 }))
    vi.stubGlobal('fetch', fetch)
    configureApi({ requestHeaders: { 'X-Example-Account': 'first' } })
    await apiGet('/example')
    await apiPost('/example', {})
    await apiPut('/example', {})
    await apiPatch('/example', {})
    await apiDelete('/example')
    await apiDelete('/example', {})
    await apiPostForm('/example', new FormData())
    for (const [, init] of fetch.mock.calls)
      expect(new Headers(init?.headers).get('X-Example-Account')).toBe('first')
    expect(new Headers(fetch.mock.calls[1][1]?.headers).get('Content-Type')).toBe('application/json')
    expect(new Headers(fetch.mock.calls[6][1]?.headers).has('Content-Type')).toBe(false)
    configureApi({ requestHeaders: {} })
    await apiGet('/example')
    expect(new Headers(fetch.mock.calls[7][1]?.headers).has('X-Example-Account')).toBe(false)
  })
})
