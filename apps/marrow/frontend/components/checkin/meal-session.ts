'use client'

import { useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { ApiError, getErrorDetail, handleMutationError } from '@f0rge/ui/api'
import { useCloneMeal, useLogFromLibrary, useLogManualMeal, useMealSessionGuard, useUploadPhoto } from '@/lib/api/hooks'
import { useAddPhotoTags } from '@/lib/api/hooks/photos'
import type { MealDraft } from './meal-draft'

export interface MealSessionProps {
  date: string
  ensureEntryExists: (requireRow: boolean) => Promise<void>
  onLogged: (id: number) => void
}

export function useMealSession({ date, ensureEntryExists, onLogged }: MealSessionProps) {
  const client = useQueryClient()
  const current = useMealSessionGuard(date)
  const upload = useUploadPhoto(date)
  const manual = useLogManualMeal(date)
  const clone = useCloneMeal(date)
  const library = useLogFromLibrary(date)
  const addTags = useAddPhotoTags(date)
  const inFlight = useRef(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')

  async function create(draft: MealDraft) {
    const { source, taggedHandles, taggedGroupIds, ingredients } = draft
    const name = draft.name.trim()
    const time = new Date(date + 'T' + draft.time)
    const mealTime = time.toISOString()
    if (source.kind === 'photo') {
      return upload.mutateAsync({ date, file: source.file, label: name, mealTime: time, taggedHandles, taggedGroupIds })
    }
    const photo = source.kind === 'manual'
      ? await manual.mutateAsync({ date, name, mealTime, ingredients })
      : source.kind === 'library'
        ? await library.mutateAsync({ date, platformMealId: source.meal.id, mealTime })
        : await clone.mutateAsync({ date, sourcePhotoId: source.meal.source_photo_id, mealTime })
    if (current() && (taggedHandles.length || taggedGroupIds.length)) {
      try {
        await addTags.mutateAsync({ photoId: photo.id, handles: taggedHandles, groupIds: taggedGroupIds })
      } catch (reason) {
        // The meal exists. Retrying the whole submission would create a duplicate.
        if (current()) handleMutationError(reason, 'Meal saved. Open it to try tagging people again.')
      }
    }
    return photo
  }

  // Serial uploads prevent filename collisions. Keep only the unsaved tail on failure.
  async function save(drafts: MealDraft[], onRemaining: (remaining: MealDraft[]) => void) {
    if (inFlight.current || !current()) return
    inFlight.current = true
    setBusy(true)
    setError('')
    let saved = 0
    try {
      await ensureEntryExists(drafts.some((draft) => draft.source.kind === 'photo'))
      for (const draft of drafts) {
        if (!current()) return
        const created = await create(draft)
        if (!current()) return
        saved++
        onLogged(created.id)
      }
      onRemaining([])
      toast.success(saved === 1 ? 'Meal logged' : `${saved} meals logged`)
    } catch (reason) {
      if (!current()) return
      const prefix = saved ? `${saved} of ${drafts.length} meals saved. ` : ''
      const message = reason instanceof ApiError && reason.status === 403
        ? 'You don’t have permission to log this meal.'
        : reason instanceof ApiError && reason.status === 409
          ? 'This day changed. Check the latest meals before trying again.'
          : getErrorDetail(reason, 'Couldn’t save the meal. Check your connection and try again.')
      setError(prefix + message)
      onRemaining(drafts.slice(saved))
    } finally {
      inFlight.current = false
      if (current()) {
        if (saved) {
          void client.invalidateQueries({ queryKey: ['meals', 'recent'] })
          void client.invalidateQueries({ queryKey: ['photos'] })
        }
        void client.invalidateQueries({ queryKey: ['entry', date] })
        setBusy(false)
      }
    }
  }

  return { busy, error, save, clearError: () => setError('') }
}
