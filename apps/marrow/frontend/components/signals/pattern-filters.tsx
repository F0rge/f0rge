import type { DietTagCatalogItem, SymptomCatalogItem } from '@/lib/api/types'
import { navigate, type Route, type Change } from '@/lib/signals/query'
import { factors, outcomes } from '@/lib/signals/patterns'
import { rangeLabel } from '@/lib/signals/calendar'
import type { Journal } from '@/lib/signals/measurements'
import { Picker, Interval } from './signal-controls'
import { PatternStory } from './pattern-story'
import { Button } from '@f0rge/ui'
import Link from 'next/link'
import { ArrowRight } from 'lucide-react'

export interface PatternProps {
  route: Route
  entries: Journal
  days: string[]
  symptoms: SymptomCatalogItem[]
  tags: DietTagCatalogItem[]
}

function MissingMeasure({ id }: { id: string }) {
  const imported = id === 'steps' || id === 'duration'
  const target = imported
    ? '/settings?panel=health'
    : id.startsWith('sym-')
      ? '/customize/symptoms'
      : id.startsWith('tag-')
        ? '/customize/catalogs?catalog=dietTags'
        : '/customize/reorder'
  return (
    <section className="missing-question">
      <h2>This comparison is unavailable</h2>
      <p>
        {imported
          ? 'There are no imported readings for this measure in this period.'
          : 'The saved question uses a measure that is hidden or no longer available. Restore it to see the same comparison.'}
      </p>
      <div className="pattern-actions">
        <Link className="primary" href={target}>
          {imported ? 'Open health data' : 'Review measures'}
        </Link>
        <Link className="soft-link" href="/signals">
          Start another comparison
        </Link>
      </div>
    </section>
  )
}

export function PatternFilters({ route, entries, days, symptoms, tags }: PatternProps) {
  const results = outcomes(symptoms)
  const { outcome, factor, size, end, today } = route
  const o = results.find((v) => v.id === outcome) ?? results[0]
  const options = factors(tags, entries, o.id)
  const f = options.find((v) => v.id === factor) ?? options[0]
  if (outcome && outcome !== o.id) return <MissingMeasure id={outcome} />
  if (factor && factor !== f.id) return <MissingMeasure id={factor} />
  const change = (patch: Change) => navigate({ tab: 'patterns', ...patch, dates: null })
  function setOutcome(id: string) {
    const validOptions = factors(tags, entries, id)
    change({ outcome: id, factor: validOptions.some((item) => item.id === f.id) ? f.id : validOptions[0].id })
  }
  return (
    <>
      <div className="analysis-filters">
        <Picker label="Outcome" options={results} current={o.id} pick={setOutcome} />
        <Picker label="Compare with" options={options} current={f.id} pick={(factor) => change({ factor })} />
        <div className="pattern-period">
          <span>{rangeLabel(days[0], end)}</span>
          <Interval
            label="Comparison period"
            options={[7, 28, 56]}
            size={size}
            pick={(n) => change({ window: String(n) })}
          />
        </div>
      </div>
      {end !== today && (
        <Button variant="ghost" className="soft-link mb-4" onClick={() => change({ until: null, date: null })}>
          Show the latest days
          <ArrowRight size={16} />
        </Button>
      )}
      <PatternStory
        route={route}
        days={days}
        entries={entries}
        outcome={o}
        factor={f}
        key={[o.id, f.id, end, size].join('/')}
      />
    </>
  )
}
