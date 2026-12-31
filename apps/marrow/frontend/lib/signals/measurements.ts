import type { Entry, HealthMetricResponse } from '@/lib/api/types'
import { getScaleLabel, isFivePoint } from '@/lib/checkin/scale-labels'

export const labels = { overall: 'Wellbeing', sleep: 'Sleep quality', stress: 'Stress', bloating: 'Bloating' }
const quality = ['Awful', 'Poor', 'OK', 'Good', 'Great']
export const scales = {
  overall: quality,
  sleep: quality,
  stress: ['None', 'Low', 'Med', 'High', 'Severe'],
  bloating: ['None', 'Mild', 'Moderate', 'Severe'],
}
export type Metric = keyof typeof labels
export const metrics = Object.keys(labels) as Metric[]
export const isMetric = (k: string | null): k is Metric => metrics.some((m) => k === m)

export interface Reading {
  entry?: Entry
  overall?: number
  sleep?: number
  stress?: number
  bloating?: number
  flare?: boolean
  sick?: boolean
  hotShower?: boolean
  coffee?: number
  alcohol?: number
  symptoms?: Record<string, number>
  completeMeals?: boolean
  addedTags?: Set<string>
  derivedTags?: Set<string>
  duration?: number
  steps?: number
}
export type Journal = Record<string, Reading>
export type DailySource = Pick<
  Entry,
  | 'overall'
  | 'schema_version'
  | 'sleep_quality'
  | 'stress'
  | 'bloating'
  | 'sick'
  | 'alcohol_units'
  | 'caffeine_servings'
  | 'symptoms_json'
  | 'photos'
  | 'user_added_flags'
  | 'photo_derived_flags'
  | 'flare'
  | 'meals_complete'
  | 'hot_shower'
>

export function readEntry(e: DailySource): Reading {
  // Map the three legacy anchors onto the same chart without changing their labels.
  const fivePoint = isFivePoint(e.schema_version)
  const level = (n: number | null) =>
    n == null || !Number.isInteger(n) || n < 1 || n > (fivePoint ? 5 : 3)
      ? undefined
      : (n - 1) * (fivePoint ? 1 : 2)
  return {
    overall: level(e.overall),
    sleep: level(e.sleep_quality),
    stress: level(e.stress),
    bloating:
      e.bloating != null && Number.isInteger(e.bloating) && e.bloating >= 0 && e.bloating <= 3
        ? e.bloating
        : undefined,
    flare: e.flare ?? undefined,
    sick: e.sick,
    hotShower: e.hot_shower,
    coffee: e.caffeine_servings ?? undefined,
    alcohol: e.alcohol_units ?? undefined,
    symptoms: e.symptoms_json ?? undefined,
    completeMeals: e.meals_complete ?? undefined,
    addedTags: new Set([...e.user_added_flags, ...e.photos.flatMap((p) => p.diet_tags ?? [])]),
    derivedTags: new Set(e.photo_derived_flags),
  }
}

export function journalFor(entries: Entry[], health: HealthMetricResponse[]): Journal {
  const journal: Journal = {}
  for (const entry of entries) journal[entry.date] = { ...readEntry(entry), entry }
  for (const h of health)
    journal[h.date] = { ...journal[h.date], duration: h.sleep_hours ?? undefined, steps: h.steps ?? undefined }
  return journal
}

export function labelFor(reading: Reading | undefined, metric: Metric) {
  const level = reading?.[metric]
  if (level === undefined) return 'Unrated'
  if (reading?.entry && metric !== 'bloating') {
    const field = metric === 'sleep' ? 'sleep_quality' : metric
    return getScaleLabel(field, reading.entry[field], reading.entry.schema_version)
  }
  return scales[metric][level]
}
