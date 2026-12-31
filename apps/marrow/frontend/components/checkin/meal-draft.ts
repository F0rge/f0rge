import type { Photo, PlatformMeal, RecentMeal } from '@/lib/api/types'
import { defaultMealTimeForEntry } from '@/lib/checkin/meal-time'

export const MAX_MEAL_INGREDIENTS = 40

export type MealSource =
  | { kind: 'manual' }
  | { kind: 'photo'; file: File }
  | { kind: 'recent'; meal: RecentMeal }
  | { kind: 'library'; meal: PlatformMeal }

export interface MealDraft {
  source: MealSource
  name: string
  time: string
  ingredients: string[]
  ingredient: string
  taggedHandles: string[]
  taggedGroupIds: string[]
}

export function mealClock(time: Date): string {
  return [time.getHours(), time.getMinutes()].map((n) => String(n).padStart(2, '0')).join(':')
}

// Marrow stores UTC and can return datetimes without a timezone suffix.
export function savedMealTime(value: string | null): Date | null {
  if (!value) return null
  const time = new Date(/(Z|[+-]\d\d:\d\d)$/i.test(value) ? value : value + 'Z')
  return Number.isNaN(time.getTime()) ? null : time
}

export function mealsInTimeOrder(photos: Photo[]) {
  const when = (photo: Photo) => savedMealTime(photo.meal_time)?.getTime() ?? Infinity
  return [...photos].sort((a, b) => when(a) - when(b))
}

export function newMeal(date: string, source: MealSource): MealDraft {
  return {
    source,
    name: source.kind === 'recent' ? source.meal.dish_name : source.kind === 'library' ? source.meal.name : '',
    time: mealClock(defaultMealTimeForEntry(date)),
    ingredients: 'meal' in source ? source.meal.ingredients ?? [] : [],
    ingredient: '',
    taggedHandles: [],
    taggedGroupIds: [],
  }
}

export function draftIssue(date: string, draft: MealDraft) {
  if (!draft.time || mealClock(new Date(date + 'T' + draft.time)) !== draft.time) {
    return { field: 'meal-time', message: 'Choose a valid time on this day.' }
  }
  if (draft.source.kind !== 'photo' && !draft.name.trim()) {
    return { field: 'meal-name', message: 'Enter a meal name.' }
  }
  if (draft.source.kind === 'manual' && draft.ingredients.length > MAX_MEAL_INGREDIENTS) {
    return { field: 'meal-ingredient-error', message: 'Keep up to 40 ingredients for a typed meal.' }
  }
  if (draft.ingredient.trim()) {
    return { field: 'meal-ingredient', message: 'Add the ingredient or clear the field.' }
  }
  return null
}

export function toggleMealCompletion(current: boolean | null, choice: boolean) {
  return current === choice ? null : choice
}

export function recentStripMeals(meals: RecentMeal[], date: string) {
  return [...meals.filter((m) => m.last_logged !== date), ...meals.filter((m) => m.last_logged === date)].slice(0, 4)
}
