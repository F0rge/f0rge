'use client'

import { useState, useEffect, useRef, useMemo, useCallback } from 'react'
import { handleMutationError } from '@f0rge/ui/api'
import { useDeletePhoto, useSupplementCatalog, useSymptomCatalog, useUserSettings } from '@/lib/api/hooks'
import { useAutosaveEntry } from '@/lib/hooks/use-autosave-entry'
import type { Entry } from '@/lib/api/types'
import { resolveEmptyDayDefaults } from './checkin-board-defaults'
import { entryDraft, revise, type Draft, type Edits } from './entry-draft'
import { useJournalSections } from './use-journal-sections'

function useDefaults(showSupplements: boolean, showSymptoms: boolean) {
  const supplements = useSupplementCatalog(false)
  const symptoms = useSymptomCatalog(false)
  const settings = useUserSettings()
  return useMemo(() => {
    const active = new Set(supplements.data?.filter((s) => !s.archived).map((s) => s.key))
    const tracked = new Set(symptoms.data?.filter((s) => !s.archived).map((s) => s.key))
    return resolveEmptyDayDefaults({
      defaultsReady: !!(settings.data && supplements.data && symptoms.data),
      defaultSupplements: !showSupplements
        ? ''
        : (settings.data?.default_supplements?.filter((k) => active.has(k)).join(',') ?? ''),
      defaultSymptoms: !showSymptoms
        ? {}
        : Object.fromEntries(
            Object.entries(settings.data?.default_symptoms ?? {}).filter(([k]) => tracked.has(k)),
          ),
    })
  }, [settings.data, supplements.data, symptoms.data, showSupplements, showSymptoms])
}

export function useCheckinBoardState(date: string, entry: Entry | null) {
  const sections = useJournalSections()
  const defaults = useDefaults(
    sections.visible.includes('supplements'),
    sections.visible.includes('symptoms'),
  )
  const deletion = useDeletePhoto()
  const [lastMeal, setLastMeal] = useState<number | null>(null)
  const mealIds = entry?.photos.map((p) => p.id) ?? []
  const [previousIds, setPreviousIds] = useState(mealIds)
  const initial = useMemo(() => entryDraft(date, entry, defaults), [date, entry, defaults])
  const [edits, setEdits] = useState<Edits | null>(null)
  // Photo mutations are separate API operations. A removed meal invalidates
  // both a prior confirmation and the undo snapshot containing that answer.
  if (previousIds.join() !== mealIds.join()) {
    setPreviousIds(mealIds)
    if (previousIds.some((id) => !mealIds.includes(id))) {
      setLastMeal(null)
      if (edits) setEdits({ current: { ...edits.current, meals_complete: null }, previous: null })
    }
  }
  const current = edits?.current ?? initial
  const update = useCallback(
    (patch: Partial<Draft>) => {
      setLastMeal(null)
      setEdits((history) => {
        const previous = history?.current ?? initial
        const next = revise(previous, patch)
        if (Object.keys(patch).every((k) => next[k as keyof Draft] === previous[k as keyof Draft]))
          return history
        return { current: next, previous }
      })
    },
    [initial],
  )

  const autosave = useAutosaveEntry({
    date,
    payload: current,
    enabled: edits !== null,
    blocked: false,
    hasExistingEntry: !!entry,
  })
  const latest = useRef(autosave)
  useEffect(() => {
    latest.current = autosave
  })
  useEffect(() => {
    const pageHide = () => latest.current.flushBeacon()
    window.addEventListener('pagehide', pageHide)
    return () => {
      window.removeEventListener('pagehide', pageHide)
      // Internal links and week navigation can unmount before the debounce timer fires.
      latest.current.flush()
    }
  }, [])

  const [defaultsAccepted, accept] = useState(false)
  const seeded =
    !entry && !edits && !defaultsAccepted && !!(defaults.supplements || Object.keys(defaults.symptoms).length)
  function keepDefaults() {
    accept(true)
    void autosave.forceFlush().catch((error) => handleMutationError(error, 'Couldn’t save defaults.'))
  }

  return {
    ...sections,
    autosave,
    current,
    update,
    seeded,
    keepDefaults,
    ensureEntryExists: async (requireRow = true) => {
      // Only a photo upload requires a day beforehand. Typed and repeated meals
      // create their day atomically, unless the user already has edits to save.
      if (requireRow || edits || entry || autosave.status !== 'idle') await autosave.forceFlush()
    },
    startBlank: () => {
      accept(true)
      update({ supplements: '', symptoms_json: {} })
    },
    mealAdded(id: number) {
      setLastMeal(id)
      setEdits((history) =>
        history
          ? {
              current: { ...history.current, meals_complete: null },
              previous: null,
            }
          : null,
      )
    },
    canUndo: !deletion.isPending && (lastMeal !== null || !!edits?.previous),
    undoLabel: lastMeal !== null ? 'Undo meal addition' : 'Undo last change',
    undo() {
      if (lastMeal !== null) {
        deletion.mutate(lastMeal, {
          onSuccess: () => setLastMeal((id) => (id === lastMeal ? null : id)),
          onError: (error) => handleMutationError(error, 'Couldn’t remove the meal.'),
        })
      } else {
        setEdits((history) => (history?.previous ? { current: history.previous, previous: null } : history))
      }
    },
    fivePoint: (entry?.schema_version ?? 5) >= 4,
    scores: { ...current, schema_version: entry?.schema_version ?? 5 },
    photos: entry?.photos ?? [],
    toggleDiet(id: string) {
      const flags = new Set(current.diet_risk.split(',').filter(Boolean))
      if (flags.has(id)) flags.delete(id)
      else flags.add(id)
      update({ diet_risk: Array.from(flags).join(',') })
    },
  }
}

export type CheckinBoardState = ReturnType<typeof useCheckinBoardState>
