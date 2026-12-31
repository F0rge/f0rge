import { useRouter, useSearchParams } from 'next/navigation'
import { useEntries } from '@/lib/api/hooks'
import { metrics, moveDay, weekDays, weekEnding, type DayScores, type Metric } from '@/lib/checkin/week'

export function useWeek(date: string, today: string, scores: DayScores) {
  const params = useSearchParams()
  const router = useRouter()
  const expanded = params.get('overview') === 'week'
  const metric = metrics.find((key) => key === params.get('metric')) ?? 'overall'
  const end = weekEnding(date, params.get('week'), today)
  const days = weekDays(end)
  const startMonth = days[0].slice(0, 7)
  const first = useEntries(startMonth)
  const last = useEntries(end.slice(0, 7))
  const entries = new Map([...(first.data ?? []), ...(last.data ?? [])].map((e) => [e.date, e]))
  const values = days.map((day) => (day === date ? scores : entries.get(day)))
  function link(day: string, until: string, key: Metric, full: boolean) {
    const query = new URLSearchParams({ week: until, metric: key })
    if (full) query.set('overview', 'week')
    return (day === today ? '/checkin' : '/checkin/' + day) + '?' + query
  }
  function step(delta: number) {
    const proposed = moveDay(end, delta)
    const until = proposed > today ? today : proposed
    const next = moveDay(until, days.indexOf(date) - 6)
    router.push(link(next, until, metric, expanded), { scroll: false })
  }
  return {
    today,
    date,
    days,
    end,
    expanded,
    metric,
    values,
    step,
    entries,
    loading: first.isLoading || last.isLoading,
    error: first.isError || last.isError,
    retry: () => {
      void first.refetch()
      if (startMonth !== end.slice(0, 7)) void last.refetch()
    },
    selectDay: (day: string, key = metric, inspect = false) => {
      const target = link(day, end, key, expanded)
      router.push(inspect ? target + '&inspect=' + key : target, { scroll: false })
    },
    setMetric: (key: Metric) => router.replace(link(date, end, key, expanded), { scroll: false }),
    toggle: link(date, end, metric, !expanded),
  }
}

export type JournalWeek = ReturnType<typeof useWeek>
