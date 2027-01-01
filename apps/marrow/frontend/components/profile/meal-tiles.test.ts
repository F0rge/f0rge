import { describe, expect, it } from 'vitest'
import type { Photo } from '@/lib/api/types'
import { mealCovers, mealStamp } from './meal-tiles'

const photo = (id: number, meal_id?: number): Photo => ({
  id, meal_id, entry_id: id, label: 'Dinner', filename: null, meal_time: null, created_at: '2026-03-10',
})

describe('profile meals', () => {
  it('only collapses repeats of the same saved dish and preserves original order', () => {
    const photos = [photo(7, 4), photo(6, 3), photo(5), photo(4, 4), photo(3), photo(2, 3)]
    expect(mealCovers(photos).map(({ id }) => id)).toEqual([7, 6, 5, 3])
    expect(photos).toHaveLength(6)
  })

  it('treats a timestamp without an offset as UTC, including across local midnight', () => {
    const bare = '2026-07-14T22:30:00'
    const local = new Date('2026-07-15T00:30:00+02:00')
    const day = local.toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' })
    const clock = local.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })
    const expected = `${day} ${clock}`
    expect(mealStamp({ ...photo(1), meal_time: bare })).toBe(expected)
    expect(mealStamp({ ...photo(1), meal_time: bare + 'Z' })).toBe(expected)
    expect(mealStamp({ ...photo(1), created_at: bare })).toBe(expected)
  })

  it('omits the stamp when neither the meal time nor the creation date is valid', () => {
    expect(mealStamp({ ...photo(1), created_at: 'invalid' })).toBe('')
  })
})
