'use client'

import { useLayoutEffect, useRef, useState } from 'react'
import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { apiGet, apiPost } from '@f0rge/ui/api'
import type { AuthUser, Entry, Photo, PlatformMeal, RecentMeal } from '../types'
import { invalidateSignals } from './signals'

function entryQuery(client: QueryClient, date: string) {
  return client.getQueryCache().find({ queryKey: ['entry', date], exact: true })
}

// Logout clears the cache. The same date in a later login has a different Query.
// Capture the owner when the editor mounts, before drafts or mutations can outlive it.
export function useMealSessionGuard(date?: string) {
  const client = useQueryClient()
  const authQuery = () => client.getQueryCache().find({ queryKey: ['auth'], exact: true })
  const [owner] = useState(() => {
    const auth = client.getQueryData<AuthUser>(['auth'])
    return {
      auth: authQuery(),
      account: auth?.email ?? auth?.handle,
      entry: date ? entryQuery(client, date) : undefined,
    }
  })
  const mounted = useRef(true)
  useLayoutEffect(() => {
    mounted.current = true
    return () => { mounted.current = false }
  }, [])

  return () => {
    const auth = client.getQueryData<AuthUser>(['auth'])
    return mounted.current && authQuery() === owner.auth && auth?.authenticated !== false &&
      (auth?.email ?? auth?.handle) === owner.account && (!date || entryQuery(client, date) === owner.entry)
  }
}

function mergePhotoIntoEntry(queryClient: QueryClient, date: string, photo: Photo) {
  queryClient.setQueryData<Entry>(['entry', date], (old) => {
    if (!old) return old
    if (old.photos.some((p) => p.id === photo.id)) return old
    return { ...old, meals_complete: null, photos: [...old.photos, photo] }
  })
  queryClient.invalidateQueries({ queryKey: ['entries'] })
  queryClient.invalidateQueries({ queryKey: ['meals', 'recent'] })
  queryClient.invalidateQueries({ queryKey: ['weather'] })
  queryClient.invalidateQueries({ queryKey: ['enriched'] })
  invalidateSignals(queryClient)
}

export function useRecentMeals(limit = 100, q?: string) {
  const trimmed = q?.trim() || undefined
  const params = new URLSearchParams({ limit: String(limit) })
  if (trimmed) params.set('q', trimmed)
  return useQuery<RecentMeal[]>({
    queryKey: ['meals', 'recent', limit, trimmed ?? ''],
    queryFn: () => apiGet(`/meals/recent?${params.toString()}`),
  })
}

function useCreateMeal<T extends { date: string }>(day: string | undefined, post: (input: T) => Promise<Photo>) {
  const client = useQueryClient()
  const current = useMealSessionGuard(day)
  return useMutation({
    onMutate: ({ date }: T) => {
      const entry = entryQuery(client, date)
      return () => entryQuery(client, date) === entry
    },
    mutationFn: (input: T) => {
      if (!current() || (day && day !== input.date)) throw new Error('Your session changed. Reload this day.')
      return post(input)
    },
    onSuccess: (photo, { date }, ownsEntry) => {
      if (!current() || !ownsEntry?.()) return
      mergePhotoIntoEntry(client, date, photo)
      void client.invalidateQueries({ queryKey: ['entry', date] })
    },
  })
}

export function useLogManualMeal(day?: string) {
  return useCreateMeal(day, async ({ date, name, mealTime, ingredients }: {
    date: string
    name: string
    mealTime: string
    ingredients: string[]
  }) => (await apiPost(`/entries/${date}/meals/manual`, {
    name, meal_time: mealTime, ingredients,
  })) as Photo)
}

export function useCloneMeal(day?: string) {
  return useCreateMeal(day, async ({ date, sourcePhotoId, mealTime }: {
    date: string
    sourcePhotoId: number
    mealTime?: string
  }) => (await apiPost(`/entries/${date}/meals/clone`, {
    source_photo_id: sourcePhotoId,
    ...(mealTime ? { meal_time: mealTime } : {}),
  })) as Photo)
}

export function usePlatformMeals({
  q,
  enabled = true,
}: { q?: string; enabled?: boolean } = {}) {
  const params = new URLSearchParams()
  if (q) params.set('q', q)
  const qs = params.toString()

  return useQuery<PlatformMeal[]>({
    queryKey: ['meals', 'library', q ?? ''],
    queryFn: () => apiGet(`/meals/library${qs ? `?${qs}` : ''}`),
    enabled,
    // Re-fetch when the sheet re-opens so a prior 5xx/empty cache cannot stick.
    refetchOnMount: 'always',
    retry: 1,
  })
}

export function useLogFromLibrary(day?: string) {
  return useCreateMeal(day, async ({ date, platformMealId, mealTime }: {
    date: string
    platformMealId: number
    mealTime?: string
  }) => (await apiPost(`/entries/${date}/meals/from-library`, {
    platform_meal_id: platformMealId,
    ...(mealTime ? { meal_time: mealTime } : {}),
  })) as Photo)
}
