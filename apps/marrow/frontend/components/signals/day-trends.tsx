import { isFivePoint } from '@/lib/checkin/scale-labels'
import { Button, cn } from '@f0rge/ui'
import { ArrowRight } from 'lucide-react'
import Link from 'next/link'
import { rangeLabel, stamp } from '@/lib/signals/calendar'
import { labels, labelFor, metrics } from '@/lib/signals/measurements'
import { navigate } from '@/lib/signals/query'
import { DayControls, Interval, Picker } from './signal-controls'
import { DayGraph } from './day-graph'

import { Ratings, type TrendsProps } from './daily-ratings'
export function DayTrends({ route, entries, days }: TrendsProps) {
  const { metric, compare, size, end, date, today, params } = route
  const selected = days.includes(date) ? date : end
  const e = entries[selected]
  const notes = e?.entry?.notes
  const rated = days.filter(
    (d) => entries[d]?.[metric] !== undefined && (!compare || entries[d]?.[compare] !== undefined),
  )
  const pick = (day: string) => navigate({ date: day, end, wholeNote: null }, true)
  const graph = { days, selected, pick, entries }
  const comparisons = [
    { id: 'none', name: 'None' },
    ...metrics.filter((m) => m !== metric).map((m) => ({ id: m, name: labels[m] })),
  ]
  return (
    <div className={cn('daily-trends', compare && 'paired')}>
      <div className="inner-heading">
        <h2>Daily trends</h2>
        <Interval
          label="Time range"
          options={[7, 14, 28]}
          size={size}
          pick={(n) => navigate({ span: String(n), end, date: end, detail: null, list: null, wholeNote: null })}
        />
      </div>
      <div className="signals-panes">
        <section className="signals-main">
          <div className="metric-options" role="group" aria-label="Chart measure">
            {metrics.map((m) => (
              <Button
                variant="ghost"
                aria-pressed={metric === m}
                key={m}
                onClick={() =>
                  navigate({ metric: m, with: m === compare ? metric : compare, detail: null, list: null })
                }
              >
                {labels[m]}
              </Button>
            ))}
          </div>
          <div className="signal-legend">
            <h2>{rangeLabel(days[0], end)}</h2>
            <Picker
              label="Compare with"
              options={comparisons}
              current={compare || 'none'}
              pick={(value) => navigate({ with: value === 'none' ? null : value })}
            />
          </div>
          <div className="signal-charts">
            {compare && <h3>{labels[metric]}</h3>}
            <DayGraph {...graph} metric={metric} />
            {compare && (
              <div className="secondary-graph">
                <h3>{labels[compare]}</h3>
                <DayGraph {...graph} metric={compare} />
              </div>
            )}
            {days.some((day) => {
              const entry = entries[day]?.entry
              return entry && !isFivePoint(entry.schema_version)
            }) && (
              <p className="period-info">
                Older three-point ratings use the low, middle and high positions. Select a day to see the original
                answer.
              </p>
            )}
            {rated.length < days.length && (
              <p className="period-info">
                {compare ? 'Both ratings recorded on ' : 'Ratings recorded on '}
                {rated.length} of {days.length} days
              </p>
            )}
          </div>
          <Ratings {...graph} route={route} />
        </section>
        <aside className="reading-summary" id="reading">
          <div className="reading-header">
            <h2 aria-live="polite">{stamp(selected)}</h2>
            <DayControls date={selected} last={end} first={days[0]} pick={pick} />
          </div>
          <dl>
            {metrics.map((m) => (
              <div className={cn((metric === m || compare === m) && 'current-metric')} key={m}>
                <dt>{labels[m]}</dt>
                <dd>{labelFor(e, m)}</dd>
              </div>
            ))}
          </dl>
          {notes?.trim() && (
            <div className="signal-notes">
              <p>{notes.length > 140 && !params.has('wholeNote') ? notes.slice(0, 140) + '…' : notes}</p>
              {notes.length > 140 && !params.has('wholeNote') && (
                <Button variant="ghost" className="soft-link" onClick={() => navigate({ wholeNote: 'yes' }, true)}>
                  Show more
                </Button>
              )}
            </div>
          )}
          <Link
            className="primary"
            href={
              '/checkin/' +
              selected +
              '?metric=' +
              metric +
              '&jump=' +
              (metric === 'bloating' ? 'gut' : 'wellbeing')
            }
          >
            Open check-in
            <ArrowRight size={16} />
          </Link>
        </aside>
      </div>
      {end !== today && (
        <Button className="soft-link" variant="ghost" onClick={() => navigate({ date: null, end: null })}>
          Show the latest days
        </Button>
      )}
    </div>
  )
}
