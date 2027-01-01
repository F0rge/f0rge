import { useState, type KeyboardEvent } from 'react'
import Link from 'next/link'
import { ArrowUpRight, CalendarDays, ChevronDown, ChevronLeft, ChevronRight } from 'lucide-react'
import { Button, cn } from '@f0rge/ui'
import { asDate, displayDay, reading, labels, metrics, metricNames } from '@/lib/checkin/week'
import type { JournalWeek } from './use-week'

const x = (i: number) => (100 * (i + 0.5)) / 7
const y = (fraction: number) => 87 - 74 * fraction
const weekday = (day: string) => displayDay(day, { weekday: 'short' })
const stamp = (day: string) => displayDay(day, { weekday: 'short', day: 'numeric', month: 'short' })

export function WeekArrows({ week }: { week: JournalWeek }) {
  return (
    <div className="overview-arrows">
      <Button variant="ghost" aria-label="Previous week" onClick={() => week.step(-7)}>
        <ChevronLeft />
      </Button>
      <Link aria-label="Choose another date" href={'/history?date=' + week.date}>
        <CalendarDays size={16} />
        {week.expanded && (
          <span>
            {displayDay(week.days[0], { day: 'numeric', month: 'short' })} –{' '}
            {displayDay(week.end, { day: 'numeric', month: 'short' })}
          </span>
        )}
      </Link>
      <Button
        variant="ghost"
        aria-label="Next week"
        onClick={() => week.step(7)}
        disabled={week.end >= week.today}
      >
        <ChevronRight />
      </Button>
    </div>
  )
}

export function WeekPlot({ week, onRead }: { week: JournalWeek; onRead?: (index: number) => void }) {
  const [inspect, hover] = useState<number | null>(null)
  const { days, values, date, metric, expanded, error, loading } = week
  const selected = inspect ?? days.indexOf(date)
  const ratings = values.map((value) => reading(value, metric))
  const axis = labels[metric]
  const at = (fraction: number) => (expanded ? 94 - 88 * fraction : y(fraction))
  const ticks = expanded ? axis.map((_, i) => at(i / (axis.length - 1))) : [13, 50, 87]
  function inspectDay(i: number) {
    hover(i)
    onRead?.(i)
  }
  function key(e: KeyboardEvent<HTMLButtonElement>, i: number) {
    const n = { Home: 0, End: 6, ArrowLeft: i - 1, ArrowRight: i + 1 }[e.key]
    if (n === undefined || n < 0 || n > 6) return
    e.preventDefault()
    e.currentTarget.parentElement?.querySelectorAll('button')[n]?.focus()
  }
  return (
    <section className="overview-paper" aria-label="Weekly overview">
      {!expanded && (
        <div className="overview-header">
          <span className="measure-choice">
            <select
              aria-label="Weekly measure"
              value={metric}
              onChange={(event) => week.setMetric(metrics.find((m) => m === event.target.value) ?? 'overall')}
            >
              {metrics.map((m) => (
                <option key={m} value={m}>
                  {metricNames[m]}
                </option>
              ))}
            </select>
            <ChevronDown size={14} />
          </span>
          <WeekArrows week={week} />
        </div>
      )}
      <div className="overview-plot">
        <div className="overview-ink" aria-hidden>
          <svg viewBox="0 0 100 100" preserveAspectRatio="none">
            {ticks.map((n) => (
              <line
                key={n}
                x1={expanded ? 0 : x(0)}
                x2={expanded ? 100 : x(6)}
                y1={n}
                y2={n}
                stroke="var(--line)"
                strokeWidth="1"
                vectorEffect="non-scaling-stroke"
              />
            ))}
            {expanded && (
              <line
                x1={x(days.indexOf(date))}
                x2={x(days.indexOf(date))}
                y1={0}
                y2={100}
                stroke="var(--sub)"
                strokeWidth="1"
                strokeDasharray="3 4"
                vectorEffect="non-scaling-stroke"
              />
            )}
            {ratings.map((v, i) => {
              const previous = ratings[i - 1]
              return !v || !previous ? null : (
                <line
                  key={i}
                  x1={x(i - 1)}
                  y1={at(previous.fraction)}
                  x2={x(i)}
                  y2={at(v.fraction)}
                  stroke="currentColor"
                  strokeWidth="2"
                  vectorEffect="non-scaling-stroke"
                />
              )
            })}
          </svg>
          {expanded &&
            axis.map((name, i) => (
              <span className="axis-label" key={name} style={{ top: ticks[i] + '%' }}>
                {name}
              </span>
            ))}
          {ratings.map(
            (v, i) =>
              v && (
                <span
                  key={days[i]}
                  className={cn('wk-dot', days[i] === date && 'picked', i === inspect && 'highlight')}
                  style={{ left: x(i) + '%', top: at(v.fraction) + '%' }}
                />
              ),
          )}
          {!ratings.some(Boolean) && !error && (
            <span className="wk-empty">{loading ? 'Loading week…' : 'No ratings this week'}</span>
          )}
        </div>
        <div className="strip" role="toolbar" aria-label="Select a day">
          {days.map((day, i) => (
            <Button
              variant="ghost"
              key={day}
              tabIndex={day === date ? 0 : -1}
              className={cn(day === date && 'picked')}
              onClick={() => week.selectDay(day)}
              aria-label={stamp(day) + ', ' + (ratings[i]?.label ?? 'Unrated')}
              onPointerEnter={(e) => {
                if (e.pointerType === 'mouse') inspectDay(i)
              }}
              onPointerLeave={() => {
                hover(null)
                onRead?.(-1)
              }}
              onFocus={() => inspectDay(i)}
              onBlur={() => {
                hover(null)
                onRead?.(-1)
              }}
              onKeyDown={(e) => key(e, i)}
              aria-pressed={day === date}
            >
              <span>{weekday(day)}</span>
              <strong>{asDate(day).getDate()}</strong>
            </Button>
          ))}
        </div>
      </div>
      <div className="overview-tail">
        {error ? (
          <Button variant="ghost" onClick={week.retry}>
            Retry week
          </Button>
        ) : (
          <span aria-live="polite">
            {weekday(days[selected])} {asDate(days[selected]).getDate()}
            <b>{ratings[selected]?.label ?? 'Unrated'}</b>
          </span>
        )}
        {!expanded && (
          <Link className="open-week" href={week.toggle}>
            Week overview
            <ArrowUpRight size={15} />
          </Link>
        )}
      </div>
    </section>
  )
}
