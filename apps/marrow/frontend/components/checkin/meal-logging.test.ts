import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'
import { FoodCard } from './cards/food-card'
import { PhotoAnalysis } from '../shared/food-analysis/photo-analysis'
import { MealCompanionsSection } from './meal-companions-section'
import { matchingIngredients } from './meal-ingredient-search'
import type { DietaryIngredient, Photo } from '@/lib/api/types'

function render(element: React.ReactElement, client = new QueryClient()) {
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, element))
}

const photo: Photo = {
  id: 9, entry_id: 3, label: 'Stew', created_at: '2026-11-05T14:00:00',
  filename: null, has_image: false, meal_time: '2026-11-05T14:00:00',
}

describe('Food card', () => {
  it('exposes an accessible header shortcut target, all logging options and no default answer', () => {
    const html = render(createElement(FoodCard, {
      date: '2026-11-05', existingPhotos: [], dietRisk: '', mealsComplete: null,
      collapsed: false, onToggleCollapsed: () => {}, onDietToggle: () => {}, onMealsCompleteChange: () => {},
      ensureEntryExists: async () => {}, onOpenPhotoFocus: () => {}, onMealAdded: () => {},
    }))
    expect(html).toContain('id="log-meal"')
    expect(html).toContain('aria-haspopup="dialog"')
    expect(html).toContain('capture="environment"')
    expect(html).toContain('multiple=""')
    expect(html).toContain('Have you logged all meals?')
    expect(html.match(/aria-pressed="false"/g)).toHaveLength(2)
    for (const text of ['Library', 'Upload', 'Camera', 'Type']) expect(html).toContain(text)
  })

  it('keeps recipient copies out of the sharing picker', () => {
    const client = new QueryClient()
    client.setQueryData(['social', 'groups'], [{ id: 'group', name: 'Shared', my_status: 'joined' }])
    const html = render(createElement(MealCompanionsSection, {
      photo: { ...photo, source_photo_id: 3, tagged_by_handle: 'friend' },
    }), client)
    expect(html).toContain('Tagged by @friend')
    expect(html).not.toContain('Search people or groups')
  })

  it('disables sharing until the meal name and time have been saved', () => {
    const client = new QueryClient()
    client.setQueryData(['social', 'groups'], [{ id: 'group', name: 'Shared', my_status: 'joined', member_count: 2 }])
    client.setQueryData(['photo-tags', photo.id], { tags: [] })
    const before = render(createElement(MealCompanionsSection, { photo, hasUnsavedChanges: true }), client)
    expect(before).toContain('Save changes before tagging anyone.')
    expect(before).toMatch(/<button[^>]+disabled/)
    const after = render(createElement(MealCompanionsSection, { photo, hasUnsavedChanges: false }), client)
    expect(after).toContain('Tagging shares this meal')
    expect(after).not.toMatch(/<button[^>]+disabled=""/)
  })

  it('filters the local catalog by name or alias and skips archived items', () => {
    const items = [
      { canonical_name: 'Basil', aliases: [{ alias: 'Manjericão' }], archived: false },
      { canonical_name: 'Basmati rice', aliases: [], archived: false },
      { canonical_name: 'Basil leaves', aliases: [], archived: true },
    ] as DietaryIngredient[]
    expect(matchingIngredients(items, '  MANJ ', 6)).toEqual([items[0]])
    expect(matchingIngredients(items, 'bas', 6)).toEqual(items.slice(0, 2))
    expect(matchingIngredients(items, 'bas', 1)).toEqual([items[0]])
    expect(matchingIngredients(items, 'B', 6)).toEqual([])
  })

  it('offers ingredient review only when editable and still awaiting confirmation', () => {
    const client = new QueryClient()
    const key = ['photo-analysis', photo.id]
    const analysis = { ingredients: [], status: 'needs_review', gluten_free_confirmed: false, lactose_free_confirmed: false }
    client.setQueryData(key, analysis)
    const view = render(createElement(PhotoAnalysis, { photoId: photo.id, mode: 'view' }), client)
    expect(view).not.toContain('Confirm ingredients')
    expect(view).not.toContain('Add ingredient')
    expect(render(createElement(PhotoAnalysis, { photoId: photo.id }), client)).toContain('Confirm ingredients')
    client.setQueryData(key, { ...analysis, status: 'confirmed' })
    expect(render(createElement(PhotoAnalysis, { photoId: photo.id }), client)).not.toContain('Confirm ingredients')
  })
})
