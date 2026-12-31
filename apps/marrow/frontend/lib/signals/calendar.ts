import { formatLocalDate } from '@f0rge/ui'

// Local noon preserves the diary date across daylight-saving transitions.
export const asDate = (day: string) => new Date(day + 'T12:00:00')
export function shift(day: string, n: number) {
  const d = asDate(day)
  d.setDate(d.getDate() + n)
  return formatLocalDate(d)
}
export const daysEnding = (end: string, length: number) =>
  Array.from({ length }, (_, i) => shift(end, i - length + 1))

export function valid(day: string | null, today: string): day is string {
  return (
    !!day &&
    /^\d{4}-\d\d-\d\d$/.test(day) &&
    day <= today &&
    day >= '1001-01-01' &&
    formatLocalDate(asDate(day)) === day
  )
}
export function display(day: string, options: Intl.DateTimeFormatOptions = { day: 'numeric', month: 'long' }) {
  return asDate(day).toLocaleDateString('en-GB', options)
}
export const weekday = (day: string, format: 'long' | 'short' = 'long') => display(day, { weekday: format })
export const stamp = (day: string) => display(day, { weekday: 'short', day: 'numeric', month: 'short' })
export const shortDay = (day: string) => display(day, { day: 'numeric', month: 'short' })
export const dateNum = (day: string) => asDate(day).getDate()
export function rangeLabel(from: string, to: string) {
  const first = from.slice(0, 7) === to.slice(0, 7) ? dateNum(from) : shortDay(from)
  return first + ' – ' + shortDay(to)
}
