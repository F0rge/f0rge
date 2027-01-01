import { formatLocalDate } from '@f0rge/ui'
import type { Treatment } from '@/lib/api/types'

type Period = Pick<Treatment, 'start_date' | 'end_date'>
const day = 86_400_000

export function shiftDate(date: string, days: number) {
  const local = new Date(date + 'T12:00:00')
  local.setDate(local.getDate() + days)
  return formatLocalDate(local)
}

// ISO calendar days are compared as UTC day numbers, independent of DST.
export function daysBetween(first: string, last: string) {
  return (Date.parse(last) - Date.parse(first)) / day
}

export function timelineRange(courses: Period[], today: string, start: string | null) {
  if (start && /^\d{4}-\d{2}-\d{2}$/.test(start) && shiftDate(start, 0) === start) {
    return { first: start, last: shiftDate(start, 89), zoom: true }
  }
  const first = courses.reduce((min, t) => t.start_date < min ? t.start_date : min, today)
  const last = courses.reduce((max, t) => {
    const end = t.end_date ?? t.start_date
    return end > max ? end : max
  }, today)
  return { first, last, zoom: false }
}

export function timelineBar(t: Period, first: string, last: string, today: string) {
  const end = t.end_date ?? (t.start_date > today ? t.start_date : today)
  if (end < first || t.start_date > last) return null
  const days = daysBetween(first, last) + 1
  const left = Math.max(0, daysBetween(first, t.start_date))
  const right = Math.min(days, daysBetween(first, end) + 1)
  return { left: left / days * 100, width: Math.max(1, right - left) / days * 100 }
}

export function treatmentView(course: Period, today: string) {
  return course.end_date && course.end_date <= today ? 'past' : 'current'
}
