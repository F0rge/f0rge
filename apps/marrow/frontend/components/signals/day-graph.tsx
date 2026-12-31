import { useState } from 'react'
import { Button, Input, cn } from '@f0rge/ui'
import { dateNum, shortDay, stamp, weekday } from '@/lib/signals/calendar'
import { labels, scales, labelFor, type Journal, type Metric } from '@/lib/signals/measurements'

interface GraphProps {
  days: string[]
  metric: Metric
  selected: string
  pick: (day: string) => void
  entries: Journal
}

export function DayGraph({ days, metric, selected, pick, entries }: GraphProps) {
  const [inspect, setInspect] = useState<string | null>(null)
  const options = scales[metric]
  const px = (i: number) => (1000 * (i + 0.5)) / days.length
  const py = (v: number) => 282 - (264 * v) / (options.length - 1)
  const marks = days.map((day, i) => {
    const n = entries[day]?.[metric]
    return n === undefined ? null : { x: px(i), y: py(n), i }
  })
  const dense = days.length > 7
  const ticks = new Set(Array.from({ length: 6 }, (_, n) => Math.round((n * (days.length - 1)) / 5)))
  const sid = days.indexOf(selected)
  const hoverIndex = inspect === null ? -1 : days.indexOf(inspect)
  const reading = (i: number) => labelFor(entries[days[i]], metric)
  return (
    <div className={cn('graph', dense && 'dense-graph')} role="group" aria-label={labels[metric] + ' by day'}>
      <div className="plot">
        {options.map((name, i) => (
          <div className="ruler" key={name} aria-hidden style={{ top: py(i) / 3 + '%' }}>
            <span>{name}</span>
          </div>
        ))}
        <svg className="trend-lines" aria-hidden viewBox="0 0 1000 300" preserveAspectRatio="none">
          <line
            className="selected-line"
            x1={px(sid)}
            x2={px(sid)}
            y1={0}
            y2={300}
            vectorEffect="non-scaling-stroke"
          />
          {marks.map((m, i) => {
            const prev = marks[i - 1]
            return prev && m ? (
              <line
                key={m.x}
                className="line"
                x1={prev.x}
                x2={m.x}
                y1={prev.y}
                y2={m.y}
                vectorEffect="non-scaling-stroke"
              />
            ) : null
          })}
        </svg>
        {marks.map(
          (m) =>
            m && (
              <span
                key={m.i}
                aria-hidden
                className={cn('square-mark', m.i === sid && 'active-point')}
                style={{ top: m.y / 3 + '%', left: m.x / 10 + '%' }}
              />
            ),
        )}
        {!marks.some(Boolean) && <span className="chart-empty">No ratings in this period</span>}
        {hoverIndex >= 0 && marks.some(Boolean) && (
          <div
            aria-hidden
            className="chart-tooltip"
            style={{
              left: 'clamp(54px, ' + px(hoverIndex) / 10 + '%, 100% - 54px)',
              top: (marks[hoverIndex]?.y ?? 145) / 3 + '%',
            }}
          >
            {shortDay(days[hoverIndex])}
            <b>{reading(hoverIndex)}</b>
          </div>
        )}
      </div>
      {dense ? (
        <div className="dense-actions">
          <Input
            type="range"
            min={0}
            max={days.length - 1}
            aria-label={'Inspect ' + labels[metric].toLowerCase() + ' by day'}
            value={sid}
            onChange={(event) => pick(days[Number(event.currentTarget.value)])}
            aria-valuetext={stamp(days[sid]) + ', ' + reading(sid)}
            style={{ width: (100 * (days.length - 1)) / days.length + '%' }}
            onFocus={() => setInspect(selected)}
            onBlur={() => setInspect(null)}
            onInput={(e) => setInspect(days[Number(e.currentTarget.value)])}
            onKeyDown={(e) => {
              if (e.key === 'Escape') setInspect(null)
            }}
          />
          <div className="axis-labels" aria-hidden>
            {days.map((day, i) =>
              ticks.has(i) ? (
                <span key={day} style={{ left: px(i) / 10 + '%' }}>
                  {dateNum(day)}
                </span>
              ) : null,
            )}
          </div>
        </div>
      ) : (
        <div className="plot-actions">
          {days.map((day, i) => (
            <Button
              key={day}
              variant="ghost"
              className="chart-day"
              aria-pressed={day === selected}
              aria-label={stamp(day) + ', ' + reading(i)}
              onClick={() => pick(day)}
              onPointerEnter={(e) => {
                if (e.pointerType === 'mouse') setInspect(day)
              }}
              onPointerLeave={() => setInspect(null)}
              onFocus={(e) => {
                if (e.currentTarget.matches(':focus-visible')) setInspect(day)
              }}
              onBlur={() => setInspect(null)}
              onKeyDown={(e) => {
                if (e.key === 'Escape') setInspect(null)
              }}
            >
              <span className="plot-caption">
                <span className="plot-weekday">{weekday(day, 'short')}</span> <span>{dateNum(day)}</span>
              </span>
            </Button>
          ))}
        </div>
      )}
    </div>
  )
}
