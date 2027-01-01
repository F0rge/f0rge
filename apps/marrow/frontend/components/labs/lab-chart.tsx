'use client'

import Link from 'next/link'
import { useState } from 'react'
import { ChevronRight } from 'lucide-react'
import { Button, formatDisplayDate, formatLocalDate } from '@f0rge/ui'
import { useTreatments } from '@/lib/api/hooks'
import { treatmentView } from '@/components/treatments/timeline'
import { flag, numericSeries, reference, resultText, type Observation } from './lab-data'

type Points = ReturnType<typeof numericSeries>

function extent(points: Points) {
  const values = points.map(p => p.value)
  return {
    min: Math.min(...values), max: Math.max(...values),
    first: Date.parse(points[0].date), last: Date.parse(points[points.length - 1].date),
  }
}

export function Spark({ points, unit }: { points: Observation[]; unit: string }) {
  const sorted = numericSeries(points, unit)
  if (!sorted.length) return null
  const { min, max, first, last } = extent(sorted)
  const coords = sorted.map(({ date, value }) => [
    first === last ? 38 : 4 + (Date.parse(date) - first) / (last - first) * 68,
    min === max ? 15 : 25 - (value - min) / (max - min) * 20,
  ])
  return <svg className="lab-spark" viewBox="0 0 76 30" aria-hidden="true">
    <polyline fill="none" stroke="currentColor" strokeWidth="1.5" points={coords.map(xy => xy.join(',')).join(' ')} />
    {coords.map(([x, y], i) => <rect key={sorted[i].reading.id} x={x - 2.4} y={y - 2.4}
      width="4.8" height="4.8" fill="currentColor" />)}
  </svg>
}

function Timeline({ points, name }: { points: Points; name: string }) {
  const { data: courses = [] } = useTreatments()
  const [picked, select] = useState<number>()
  const [overlay, show] = useState(false)
  const { min, max, first, last } = extent(points)
  const latest = points[points.length - 1]
  const selected = points.find(p => p.reading.id === picked) ?? latest
  const { ref_low: low, ref_high: high, ref_text: text, unit } = selected.reading
  const ticks = Array.from(new Set([max, min]))
  const x = (date: string) => last === first ? 50 : 5 + (Date.parse(date) - first) / (last - first) * 90
  const y = (value: number) => min === max ? 50 : 86 - (value - min) / (max - min) * 72
  const sameRange = points.every(({ reading: r }) => r.ref_low === low && r.ref_high === high && r.ref_text === text)
  const top = high == null ? 0 : Math.max(0, y(high))
  const bottom = low == null ? 100 : Math.min(100, y(low))
  const shade = sameRange && !text && min !== max && (low != null || high != null) && bottom > top
  const treatments = courses.flatMap(course =>
    [course.start_date, course.end_date].flatMap((date, i) =>
      date && date >= points[0].date && date <= latest.date
        ? [{ date, course, action: i ? 'ended' : 'started' }] : [],
    )).sort((a, b) => a.date.localeCompare(b.date))
  const readout = reference(selected.reading)
  const today = formatLocalDate(new Date())

  return <div className="lab-timeline">
    <div className="lab-now" aria-live="polite">
      <strong>{selected.value} <span>{unit}</span></strong>
      <span>{formatDisplayDate(selected.date)}</span>
    </div>
    <div className="lab-plot-grid">
      <div className="lab-axis-labels">{ticks.map(v => <span key={v} style={{ top: y(v) + '%' }}>{v}</span>)}</div>
      <div className="lab-graph">
        <svg className="rec-plot" viewBox="0 0 400 150" preserveAspectRatio="none" role="img"
          aria-label={name + ' over time. Values and dates follow in the list.'}>
          {shade && <path d={'M0 ' + top * 1.5 + 'H400V' + bottom * 1.5 + 'H0Z'} fill="var(--faint)" />}
          {ticks.map(v => <line key={v} x1={0} x2={400} y1={y(v) * 1.5} y2={y(v) * 1.5} stroke="var(--line)" />)}
          {overlay && treatments.map(({ date, course, action }) => <line key={course.id + action} x1={x(date) * 4}
            y1="0" x2={x(date) * 4} y2="150" stroke="var(--sub)" strokeDasharray="4 4" />)}
          <polyline fill="none" stroke="var(--ink)" strokeWidth="2" vectorEffect="non-scaling-stroke"
            points={points.map(p => x(p.date) * 4 + ',' + y(p.value) * 1.5).join(' ')} />
        </svg>
        {points.map(({ date, reading, value }, i) => <Button variant="ghost" key={reading.id}
          className="lab-mark" aria-pressed={selected.reading.id === reading.id}
          aria-label={formatDisplayDate(date) + ', ' + resultText(reading)}
          style={{ left: x(date) + '%', top: y(value) + '%' }} data-flagged={!!flag(reading)}
          onClick={() => select(reading.id)} onFocus={() => select(reading.id)}
          onPointerEnter={e => { if (e.pointerType === 'mouse') select(reading.id) }}
          onKeyDown={e => {
            const next = ({ ArrowLeft: i - 1, ArrowRight: i + 1, Home: 0, End: points.length - 1 })[e.key]
            if (next === undefined || !points[next]) return
            e.preventDefault()
            e.currentTarget.parentElement?.querySelectorAll('button')[next]?.focus()
          }}><span /></Button>)}
      </div>
    </div>
    <div className="lab-axis-dates"><span>{formatDisplayDate(points[0].date)}</span>
      {last > first && <span>{formatDisplayDate(latest.date)}</span>}</div>
    {readout && <div className="lab-range">{shade && <i aria-hidden />}
      {sameRange ? 'Reference range' : 'Reference for this result'} {readout} {!text && unit}</div>}
    {!!treatments.length && <>
      <Button className="rec-link" variant="ghost" aria-expanded={overlay} onClick={() => show(!overlay)}>
        {overlay ? 'Hide treatment dates' : 'Show treatment dates'}
      </Button>
      {overlay && <div className="lab-events">{treatments.map(({ date, course, action }) =>
        <Link key={course.id + action} href={'/treatments?recView=' + treatmentView(course, today) + '&recId=' + course.id}>
          <span>{formatDisplayDate(date)}</span>{course.name} {action}<ChevronRight size={14} />
        </Link>)}</div>}
    </>}
  </div>
}

export function ResultChart({ readings, name }: { readings: Observation[]; name: string }) {
  const units = Array.from(new Set(readings.flatMap(r =>
    !r.review && r.reading.value != null ? [r.reading.unit ?? ''] : [])))
  const [selected, set] = useState(units[0])
  if (!units.length) return <p className="rec-status">
    {!readings.length ? 'No results for this marker yet.' :
      readings.some(r => !r.review) ? 'Text results are listed below.' : 'Review your report to see this trend.'}
  </p>
  const current = units.includes(selected) ? selected : units[0]
  return <>
    {units.length > 1 && <div className="lab-units">
      <p>Each unit has a separate chart.</p>
      <div className="lab-switch" role="group" aria-label="Chart unit">
        {units.map(u => <Button key={u} variant="ghost" aria-pressed={current === u} onClick={() => set(u)}>
          {u || 'No unit'}
        </Button>)}
      </div>
    </div>}
    <Timeline key={current} points={numericSeries(readings, current)} name={name} />
  </>
}
