import { formatLocalDate } from '@f0rge/ui'

export function localDay(date: string) {
  return new Date(date + 'T12:00:00')
}

export function validDay(date: string) {
  return /^[1-9]\d{3}-\d{2}-\d{2}$/.test(date) && formatLocalDate(localDay(date)) === date
}

export function historyDate(date: string | null, month: string | null, today: string) {
  if (date && validDay(date)) return date > today ? today : date
  if (!month || !validDay(month + '-01') || month >= today.slice(0, 7)) return today
  const start = localDay(month + '-01')
  return formatLocalDate(new Date(start.getFullYear(), start.getMonth() + 1, 0))
}

export function shiftMonth(date: string, delta: number, today: string) {
  const d = localDay(date)
  const target = new Date(d.getFullYear(), d.getMonth() + delta, 1)
  const end = new Date(target.getFullYear(), target.getMonth() + 1, 0)
  target.setDate(Math.min(d.getDate(), end.getDate()))
  return historyDate(formatLocalDate(target), null, today)
}

export function keyTarget(key: string, date: string, today: string) {
  if (key === 'PageUp' || key === 'PageDown') return shiftMonth(date, key === 'PageUp' ? -1 : 1, today)
  const d = localDay(date)
  const weekday = (d.getDay() + 6) % 7
  const offsets: Record<string, number> = {
    ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7, Home: -weekday, End: 6 - weekday,
  }
  if (!Object.hasOwn(offsets, key)) return null
  d.setDate(d.getDate() + offsets[key])
  const next = formatLocalDate(d)
  return next > today ? today : next
}
