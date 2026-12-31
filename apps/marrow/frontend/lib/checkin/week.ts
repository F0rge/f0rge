import { formatLocalDate } from '@f0rge/ui'
import type { Entry } from '@/lib/api/types'

export const labels = {
  overall: ['Awful', 'Poor', 'OK', 'Good', 'Great'],
  sleep: ['Awful', 'Poor', 'OK', 'Good', 'Great'],
  stress: ['None', 'Low', 'Med', 'High', 'Severe'],
  bloating: ['None', 'Mild', 'Moderate', 'Severe'],
}
export const legacyLabels = {
  overall: ['Very Poor', 'Standard', 'Very Good'],
  sleep: ['Poor', 'OK', 'Good'],
  stress: ['Low', 'Medium', 'High'],
  bloating: labels.bloating,
}
export const metrics = ['overall', 'sleep', 'stress', 'bloating'] as const
export type Metric = (typeof metrics)[number]
export const metricNames = {
  overall: 'Wellbeing',
  sleep: 'Sleep quality',
  stress: 'Stress',
  bloating: 'Bloating',
}

export function asDate(day: string) {
  return new Date(day + 'T12:00:00')
}

export function displayDay(day: string, format: Intl.DateTimeFormatOptions) {
  return asDate(day).toLocaleDateString('en-GB', format)
}

export function moveDay(day: string, count: number) {
  const d = asDate(day)
  d.setDate(d.getDate() + count)
  return formatLocalDate(d)
}

export function validDay(day: string | null, today: string): day is string {
  return (
    !!day &&
    /^\d{4}-\d{2}-\d{2}$/.test(day) &&
    day <= today &&
    day >= '0001-01-01' &&
    formatLocalDate(asDate(day)) === day
  )
}

export function weekEnding(day: string, requested: string | null, today: string) {
  if (validDay(requested, today) && requested >= day && moveDay(requested, -6) <= day) return requested
  return day >= moveDay(today, -6) ? today : day
}

export function weekDays(end: string) {
  return Array.from({ length: 7 }, (_, index) => moveDay(end, index - 6))
}

export type DayScores = Pick<Entry, 'overall' | 'bloating' | 'sleep_quality' | 'stress' | 'schema_version'>

// A legacy 3-point midpoint and a current 5-point midpoint plot at the same height.
// Retain the actual recorded label and keep gaps distinct from the lowest rating.
export function reading(entry: DayScores | undefined, metric: Metric) {
  if (!entry) return null
  const value = entry[metric === 'sleep' ? 'sleep_quality' : metric]
  if (value == null) return null
  const names = (entry.schema_version >= 4 ? labels : legacyLabels)[metric]
  const index = value - (metric === 'bloating' ? 0 : 1)
  if (names[index] == null) return null
  return { label: names[index], fraction: index / (names.length - 1) }
}
