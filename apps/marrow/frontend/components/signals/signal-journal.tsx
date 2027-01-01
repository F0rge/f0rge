import { FetchError } from '@f0rge/ui'
import { useEntries, useDietTagCatalog, useSymptomCatalog, useHealthMetricsRange } from '@/lib/api/hooks'
import { daysEnding } from '@/lib/signals/calendar'
import { journalFor } from '@/lib/signals/measurements'
import type { Route } from '@/lib/signals/query'
import { DayEvidence } from './day-evidence'
import { DayTrends } from './day-trends'
import { PatternFilters } from './pattern-filters'
import { SignalsLoading } from './signal-controls'

export function SignalJournal({ route }: { route: Route }) {
  const { end, size, view } = route
  // Two extra days establish the previous outcome even for the first flare start.
  // At most 58 days span three calendar months. Duplicate month keys share a query.
  const range = daysEnding(end, size + 2)
  const months = [...new Set(range.map((day) => day.slice(0, 7)))]
  const first = useEntries(months[0])
  const middle = useEntries(months[1] ?? months[0])
  const last = useEntries(months[2] ?? months[0])
  const health = useHealthMetricsRange(view === 'trends' ? '' : range[0], end)
  const symptoms = useSymptomCatalog()
  const tags = useDietTagCatalog()
  const sources = [first, middle, last].slice(0, months.length)
  const extras = view === 'trends' ? [] : [symptoms, tags, health]
  const failure = sources.find((s) => s.isError)
  if (failure)
    return (
      <FetchError
        message="Couldn’t load your check-ins."
        onRetry={() => {
          for (const source of sources) if (source.isError) void source.refetch()
        }}
      />
    )
  if (sources.some((s) => s.isPending) || extras.some((s) => s.isPending)) return <SignalsLoading />
  const records = sources.flatMap((s) => s.data ?? []).filter((e) => e.date >= range[0] && e.date <= end)
  const entries = journalFor(records, view === 'trends' ? [] : (health.data ?? []))
  const days = range.slice(2)
  if (view === 'trends') return <DayTrends {...{ route, entries, days }} />
  const partial = extras.find((s) => s.isError)
  const catalog = { symptoms: symptoms.data ?? [], tags: tags.data ?? [] }
  return (
    <>
      {partial && (
        <FetchError
          message="Some measures couldn’t load. Other comparisons are available."
          onRetry={() => {
            for (const source of extras) if (source.isError) void source.refetch()
          }}
        />
      )}
      {view === 'day' ? (
        <DayEvidence key={route.date} {...{ route, entries, days, ...catalog }} />
      ) : (
        <PatternFilters {...{ route, entries, days, ...catalog }} />
      )}
    </>
  )
}
