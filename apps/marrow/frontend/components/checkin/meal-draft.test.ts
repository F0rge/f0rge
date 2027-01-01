import { describe, expect, it } from 'vitest'
import type { Photo, RecentMeal } from '@/lib/api/types'
import { mealTimeShortcuts } from './meal-time-chips'
import { draftIssue, mealClock, mealsInTimeOrder, newMeal, recentStripMeals, savedMealTime, toggleMealCompletion } from './meal-draft'

const date = '2026-03-16'

function recent(id: number, last_logged: string): RecentMeal {
  return { source_photo_id: id, dish_name: 'Lunch ' + id, ingredients: ['Rice'], diet_flags: [], last_logged, times_logged: 1 }
}

describe('Meal logging', () => {
  it.each([
    [null, true, true], [null, false, false],
    [false, true, true], [true, false, false],
    [true, true, null], [false, false, null],
  ] as const)('sets or clears completion from %s on %s', (before, choice, after) => {
    expect(toggleMealCompletion(before, choice)).toBe(after)
  })

  it('uses UTC for bare server timestamps and respects explicit offsets', () => {
    const utc = '2026-03-16T08:03:00.000Z'
    expect(savedMealTime('2026-03-16T08:03:00')?.toISOString()).toBe(utc)
    expect(savedMealTime('2026-03-16T09:03:00+01:00')?.toISOString()).toBe(utc)
    expect(savedMealTime(utc)?.toISOString()).toBe(utc)
    expect(savedMealTime(null)).toBeNull()
    expect(savedMealTime('invalid')).toBeNull()
    expect(mealClock(new Date(2026, 2, 16, 8, 3))).toBe('08:03')
  })

  it('offers relative times only when they fall on the entry’s local date', () => {
    const now = new Date(2026, 2, 16, 1, 30)
    expect(mealTimeShortcuts(date, now)).toEqual([0, 1])
    expect(mealTimeShortcuts('2026-03-15', now)).toEqual([2, 3])
    expect(mealTimeShortcuts('2026-03-14', now)).toEqual([])
  })

  it('orders a copy of the meal list by time, placing unknown times last', () => {
    const photos = [{ id: 1, meal_time: null }, { id: 2, meal_time: date + 'T09:00:00' },
      { id: 3, meal_time: date + 'T08:30:00Z' }] as Photo[]
    expect(mealsInTimeOrder(photos).map((photo) => photo.id)).toEqual([3, 2, 1])
    expect(photos.map((photo) => photo.id)).toEqual([1, 2, 3])
  })

  it('shows up to four repeats, preferring other days without changing the source order', () => {
    const meals = [recent(1, date), recent(2, '2026-03-15'), recent(3, '2026-03-14'), recent(4, date), recent(5, '2026-03-13')]
    expect(recentStripMeals(meals, date).map((meal) => meal.source_photo_id)).toEqual([2, 3, 5, 1])
    expect(meals[0].source_photo_id).toBe(1)
  })

  it('requires a time, meal name and committed ingredients for manual meals', () => {
    const meal = newMeal(date, { kind: 'manual' })
    expect(draftIssue(date, { ...meal, name: '   ' })?.field).toBe('meal-name')
    expect(draftIssue(date, { ...meal, time: '' })?.field).toBe('meal-time')
    expect(draftIssue(date, { ...meal, name: 'Soup', ingredient: 'garlic' })?.field).toBe('meal-ingredient')
    expect(draftIssue(date, { ...meal, name: 'Soup', ingredients: ['garlic'] })).toBeNull()
  })

  it('checks the ingredient limit when a copied dish becomes a typed meal', () => {
    const meal = newMeal(date, { kind: 'recent', meal: recent(1, date) })
    const ingredients = Array.from({ length: 41 }, (_, i) => String(i))
    const typed = { ...meal, source: { kind: 'manual' } as const, ingredients }
    expect(draftIssue(date, typed)?.field).toBe('meal-ingredient-error')
    expect(draftIssue(date, { ...typed, ingredients: ingredients.slice(1) })).toBeNull()
    expect(draftIssue(date, { ...meal, ingredients })).toBeNull()
  })

  it('leaves the name optional for photos and never carries over people when repeating', () => {
    const picture = newMeal(date, { kind: 'photo', file: new File(['x'], 'meal.png', { type: 'image/png' }) })
    expect(draftIssue(date, picture)).toBeNull()
    const repeat = newMeal(date, { kind: 'recent', meal: recent(6, date) })
    expect(repeat).toMatchObject({ name: 'Lunch 6', ingredients: ['Rice'], taggedHandles: [], taggedGroupIds: [] })
  })
})
