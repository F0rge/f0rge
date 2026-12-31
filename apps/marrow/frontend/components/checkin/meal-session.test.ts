import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { apiDelete, apiPost, apiPostForm } from '@f0rge/ui/api'
import { useDeletePhoto } from '@/lib/api/hooks/photos'
import { newMeal, type MealDraft } from './meal-draft'
import { useMealSession } from './meal-session'

vi.mock('@f0rge/ui/api', async (original) => ({
  ...await original<typeof import('@f0rge/ui/api')>(),
  apiPost: vi.fn(),
  apiPostForm: vi.fn(),
  apiDelete: vi.fn(),
}))
vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }))

const date = '2026-03-16'
const recentKey = ['meals', 'recent', 100, 'rice']
const entryKey = ['entry', date]

function deferred() {
  let resolve!: (value: { id: number }) => void
  const promise = new Promise<{ id: number }>((done) => { resolve = done })
  return { promise, resolve }
}

function session() {
  const client = new QueryClient()
  client.setQueryData(['auth'], { authenticated: true, email: 'first@example.com' })
  client.setQueryData(recentKey, [])
  client.setQueryData(entryKey, { photos: [] })
  const onLogged = vi.fn()
  const ensureEntryExists = vi.fn(async () => {})
  const onRemaining = vi.fn()
  const Probe = vi.fn<(props: {
    save: ReturnType<typeof useMealSession>['save']
    remove: ReturnType<typeof useDeletePhoto>['mutateAsync']
  }) => null>().mockReturnValue(null)
  function Harness() {
    const { save } = useMealSession({ date, ensureEntryExists, onLogged })
    const { mutateAsync: remove } = useDeletePhoto()
    return createElement(Probe, { save, remove })
  }
  renderToStaticMarkup(createElement(QueryClientProvider, { client }, createElement(Harness)))
  return { client, ...Probe.mock.calls[0][0], onLogged, onRemaining, ensureEntryExists }
}

describe('Meal membership', () => {
  beforeEach(() => vi.resetAllMocks())

  it('invalidates both the day and filtered recent meals when Undo deletes a meal', async () => {
    const { client, remove } = session()
    await remove(17)
    expect(apiDelete).toHaveBeenCalledWith('/photos/17')
    expect(client.getQueryState(entryKey)?.isInvalidated).toBe(true)
    expect(client.getQueryState(recentKey)?.isInvalidated).toBe(true)
  })

  it('registers the new IDs of typed and repeated meals and sends a local time as ISO', async () => {
    const { save, onLogged, onRemaining, ensureEntryExists, client } = session()
    const typed = { ...newMeal(date, { kind: 'manual' }), name: ' Rice ', time: '13:11' }
    const repeat = newMeal(date, { kind: 'recent', meal: {
      source_photo_id: 3, dish_name: 'Rice', ingredients: [], diet_flags: [], last_logged: date, times_logged: 1,
    } })
    vi.mocked(apiPost).mockResolvedValueOnce({ id: 8 }).mockResolvedValueOnce({ id: 9 })
    await save([typed], onRemaining)
    await save([repeat], onRemaining)
    expect(apiPost).toHaveBeenCalledWith('/entries/' + date + '/meals/manual', {
      name: 'Rice', meal_time: new Date(date + 'T13:11').toISOString(), ingredients: [],
    })
    expect(apiPost).toHaveBeenCalledWith('/entries/' + date + '/meals/clone', {
      source_photo_id: 3, meal_time: new Date(date + 'T' + repeat.time).toISOString(),
    })
    expect(ensureEntryExists.mock.calls).toEqual([[false], [false]])
    expect(onLogged.mock.calls).toEqual([[8], [9]])
    expect(client.getQueryState(entryKey)?.isInvalidated).toBe(true)
  })

  it('does not send the first upload if logout occurs while preparing the day', async () => {
    const { client, save, onRemaining, ensureEntryExists } = session()
    const ready = deferred()
    ensureEntryExists.mockImplementationOnce(async () => { await ready.promise })
    const photo = newMeal(date, { kind: 'photo', file: new File(['x'], 'image.png', { type: 'image/png' }) })
    const saving = save([photo], onRemaining)
    client.clear()
    ready.resolve({ id: 8 })
    await saving
    expect(apiPostForm).not.toHaveBeenCalled()
    expect(onRemaining).not.toHaveBeenCalled()
  })

  it('stops a delayed batch when a new login owns the same date', async () => {
    const { client, save, onLogged, onRemaining, ensureEntryExists } = session()
    const first = deferred()
    vi.mocked(apiPostForm).mockReturnValueOnce(first.promise)
    const drafts = ['one.png', 'two.png'].map((name) =>
      newMeal(date, { kind: 'photo', file: new File(['x'], name, { type: 'image/png' }) }))
    const saving = save(drafts, onRemaining)
    await vi.waitFor(() => expect(apiPostForm).toHaveBeenCalledOnce())
    expect(ensureEntryExists).toHaveBeenCalledWith(true)
    client.clear()
    client.setQueryData(entryKey, { id: 45, photos: [] })
    first.resolve({ id: 9 })
    await saving
    expect(apiPostForm).toHaveBeenCalledOnce()
    expect(onLogged).not.toHaveBeenCalled()
    expect(onRemaining).not.toHaveBeenCalled()
    expect(client.getQueryState(entryKey)?.isInvalidated).toBe(false)
  })

  it.each(['clear', 'replace date', 'replace account'])('withholds delayed meal merges and tags on %s', async (change) => {
    const { client, save, onLogged, onRemaining } = session()
    const response = deferred()
    vi.mocked(apiPost).mockReturnValueOnce(response.promise)
    const draft = { ...newMeal(date, { kind: 'manual' }), name: 'Rice', taggedHandles: ['someone'] }
    const saving = save([draft], onRemaining)
    await vi.waitFor(() => expect(apiPost).toHaveBeenCalledOnce())
    if (change === 'clear') client.clear()
    else if (change === 'replace date') client.removeQueries({ queryKey: entryKey })
    else client.setQueryData(['auth'], { authenticated: true, email: 'other@example.com' })
    const fresh = { id: 45, photos: [], meals_complete: true }
    client.setQueryData(entryKey, fresh)
    response.resolve({ id: 8 })
    await saving
    expect(apiPost).toHaveBeenCalledOnce()
    expect(onLogged).not.toHaveBeenCalled()
    expect(onRemaining).not.toHaveBeenCalled()
    expect(client.getQueryData(entryKey)).toEqual(fresh)
    expect(client.getQueryState(entryKey)?.isInvalidated).toBe(false)
  })

  it('reports each uploaded ID once and keeps only unsaved drafts after a partial failure', async () => {
    const { save, onLogged, onRemaining } = session()
    const photo = (name: string): MealDraft =>
      newMeal(date, { kind: 'photo', file: new File(['x'], name, { type: 'image/png' }) })
    const drafts = [photo('a.png'), photo('b.png'), photo('c.png')]
    vi.mocked(apiPostForm).mockResolvedValueOnce({ id: 42 }).mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValueOnce({ id: 43 }).mockResolvedValueOnce({ id: 44 })
    await save(drafts, onRemaining)
    expect(onLogged.mock.calls).toEqual([[42]])
    expect(onRemaining).toHaveBeenCalledWith(drafts.slice(1))
    await save(onRemaining.mock.calls[0][0], onRemaining)
    expect(onLogged.mock.calls).toEqual([[42], [43], [44]])
    expect(onRemaining).toHaveBeenLastCalledWith([])
    expect(vi.mocked(apiPostForm).mock.calls.map(([, data]) => (data.get('file') as File).name))
      .toEqual(['a.png', 'b.png', 'b.png', 'c.png'])
  })
})
