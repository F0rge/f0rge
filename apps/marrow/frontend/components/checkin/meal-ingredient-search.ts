'use client'

import { useIngredientCatalog } from '@/lib/api/hooks'
import type { DietaryIngredient } from '@/lib/api/types'

export function matchingIngredients(items: DietaryIngredient[], input: string, limit: number) {
  const query = input.trim().toLowerCase()
  if (query.length < 2) return []
  const matches: DietaryIngredient[] = []
  for (const item of items) {
    if (item.archived) continue
    const name = item.canonical_name.toLowerCase()
    if (name.includes(query) || item.aliases.some(({ alias }) => alias.toLowerCase().includes(query))) {
      matches.push(item)
      if (matches.length === limit) break
    }
  }
  return matches
}

export function useMealIngredientSearch(input: string, limit: number) {
  // Load the user's catalog once. Draft ingredient names stay out of request URLs.
  const catalog = useIngredientCatalog('', false, { enabled: input.trim().length >= 2 })
  return {
    data: matchingIngredients(catalog.data ?? [], input, limit),
    isLoading: catalog.isLoading,
    isFetching: catalog.isFetching,
    isError: catalog.isError,
  }
}
