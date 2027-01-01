import type { Entry, EntryCreate } from '@/lib/api/types'
import type { EmptyDayDefaults } from './checkin-board-defaults'

/** Only editable scalar data. Photos and custom tracker records have separate mutations. */
export function entryDraft(date: string, entry: Entry | null, defaults: EmptyDayDefaults) {
  const legacy = entry?.stool_normal
  const stool = entry?.stool_status ?? (legacy == null ? null : legacy ? 'normal' : 'abnormal')
  return {
    date,
    overall: entry?.overall ?? null,
    sleep_quality: entry?.sleep_quality ?? null,
    stress: entry?.stress ?? null,
    bloating: entry?.bloating ?? null,
    stool_status: stool,
    bristol_type: stool === 'abnormal' ? (entry?.bristol_type ?? null) : null,
    stool_completeness: entry?.stool_completeness ?? null,
    flare: entry?.flare ?? null,
    meals_complete: entry?.meals_complete ?? null,
    diet_risk: entry?.user_added_flags?.join(',') ?? entry?.diet_risk ?? '',
    supplements: entry ? entry.supplements : defaults.supplements,
    symptoms_json: entry ? (entry.symptoms_json ?? {}) : defaults.symptoms,
    symptom_events: entry?.symptom_events ?? [],
    medications: entry?.medications ?? [],
    sick: entry?.sick ?? false,
    hot_shower: entry?.hot_shower ?? false,
    alcohol_units: entry?.alcohol_units ?? null,
    caffeine_servings: entry?.caffeine_servings ?? null,
    notes: entry?.notes ?? '',
  } satisfies EntryCreate
}

export type Draft = ReturnType<typeof entryDraft>
export interface Edits {
  current: Draft
  previous: Draft | null
}

export function revise(previous: Draft, patch: Partial<Draft>): Draft {
  const next = { ...previous, ...patch }
  if (next.stool_status !== 'abnormal') next.bristol_type = null
  if (next.stool_status === 'none' || next.stool_status == null) next.stool_completeness = null
  return next
}
