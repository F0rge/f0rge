import { Button } from '@f0rge/ui'
import { ArrowUpRight, ChevronRight } from 'lucide-react'
import { ObservedDay } from './observed-day'
import { display, weekday, shift, shortDay, stamp } from '@/lib/signals/calendar'
import { outcomes, factors } from '@/lib/signals/patterns'
import { navigate } from '@/lib/signals/query'
import { DayControls } from './signal-controls'
import { Earlier, TrackerContext } from './day-context'
import type { PatternProps } from './pattern-filters'

export function DayEvidence({ entries, route, days, symptoms, tags }: PatternProps) {
  const { date, today, params } = route
  const entry = entries[date] ?? {}
  const prior = shift(date, -1)
  const earlier = entries[prior] ?? {}
  const score = entry.overall
  const id = entry.flare
    ? earlier.flare === false
      ? 'onset'
      : 'flare'
    : score !== undefined && score >= 3
      ? 'good'
      : score !== undefined && score <= 1
        ? 'bad'
        : (entry.bloating ?? 0) >= 2
          ? 'bloat'
          : entry.sick
            ? 'sick'
            : (entry.stress ?? 0) >= 3
              ? 'stress'
              : undefined
  const o = outcomes(symptoms).find((t) => t.id === id)
  const options = factors(tags, entries, o?.id || '')
  const core = options.filter((f) => f.lag && !f.id.startsWith('tag-'))
  const food = options.filter((f) => f.id.startsWith('tag-'))
  const more = params.get('tags') === 'all'
  const context = { entries, date, days: days.slice(0, -1), outcome: o }
  return (
    <div className="day-evidence">
      <div className="evidence-nav">
        <h2 aria-live="polite">
          {weekday(date)},{' '}
          {display(date, {
            month: 'long',
            day: 'numeric',
            year: date.slice(0, 4) === today.slice(0, 4) ? undefined : 'numeric',
          })}
        </h2>
        <DayControls date={date} last={today} pick={(day) => navigate({ date: day }, true)} />
      </div>
      <div className="day-evidence-grid">
        <ObservedDay {...{ entry, earlier, date, prior, symptoms }} />
        <section className="antecedents">
          <h3>What came before</h3>
          <p className="definition">
            {o
              ? 'The counts show how often you recorded ' +
                o.singular +
                ' in the ' +
                context.days.length +
                ' preceding days. ' +
                shortDay(date) +
                ' is excluded.'
              : 'Review last night’s sleep and the previous day’s entries. Select a row to check the original record.'}
          </p>
          <h4>The night before</h4>
          {options
            .filter((f) => !f.lag)
            .map((f) => (
              <Earlier key={f.id} factor={f} {...context} />
            ))}
          <h4>{stamp(prior)}</h4>
          {core.map((f) => (
            <Earlier key={f.id} factor={f} {...context} />
          ))}
          <TrackerContext date={prior} />
          {food.length > 0 && (
            <>
              <Button
                className="action-row diet-disclosure"
                variant="ghost"
                aria-expanded={more}
                onClick={() => navigate({ tags: more ? null : 'all' }, true)}
              >
                Food and drink tags
                <ChevronRight size={17} />
              </Button>
              {more && food.map((f) => <Earlier key={f.id} factor={f} {...context} />)}
            </>
          )}
          {o && (
            <p className="definition day-limits">
              These comparisons can suggest questions. Other differences between days may explain the pattern.
            </p>
          )}
          <Button
            className="soft-link"
            variant="ghost"
            onClick={() =>
              navigate({
                tab: 'patterns',
                until: params.get('until') || date,
                outcome: params.has('until') ? params.get('outcome') : o?.id || null,
                factor: params.has('until') ? params.get('factor') : null,
                dates: null,
              })
            }
          >
            {params.has('until') ? 'Back to comparison' : 'Explore patterns'}
            <ArrowUpRight size={15} />
          </Button>
        </section>
      </div>
    </div>
  )
}
