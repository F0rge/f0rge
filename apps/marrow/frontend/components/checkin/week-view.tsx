import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import Link from 'next/link'
import { useSearchParams } from 'next/navigation'
import { ArrowLeft, ArrowUpRight, ChevronRight } from 'lucide-react'
import { Button, cn } from '@f0rge/ui'
import type { CardId } from '@/lib/checkin/card-order'
import { metricNames, metrics, displayDay, labels, legacyLabels, reading } from '@/lib/checkin/week'
import type { JournalWeek } from './use-week'
import type { CheckinBoardState } from './use-checkin-board-state'
import { SaveStatus, sectionNames } from './journal-header'
import { WeekArrows, WeekPlot } from './week-plot'
import { ScaleInput } from './scale-input'

interface WeekProps {
  week: JournalWeek
  state: CheckinBoardState
  render: Record<CardId, () => ReactNode>
  defaults: ReactNode
}

function Ratings({ week }: { week: JournalWeek }) {
  const { days, metric, end, date, values } = week
  const compare = new URLSearchParams({
    tab: 'trends',
    metric,
    end,
    span: '7',
    with: metric === 'sleep' ? 'overall' : 'sleep',
  })
  function navigate(e: KeyboardEvent<HTMLButtonElement>, i: number) {
    const next = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: 6 }[e.key]
    if (next === undefined) return
    e.preventDefault()
    e.currentTarget.parentElement?.querySelectorAll('button')[next]?.focus()
  }
  return (
    <section className="readings">
      <div className="readings-head">
        <h2>Daily ratings</h2>
        <Link href={'/signals?' + compare}>
          Compare trends
          <ArrowUpRight size={15} />
        </Link>
      </div>
      <div className="reading-table" role="group" aria-label="Daily ratings">
        <div className="reading-line reading-days">
          <span />
          {days.map((day) => (
            <span key={day} className={cn(date === day && 'current')}>
              {displayDay(day, { weekday: 'short' })}
            </span>
          ))}
        </div>
        {metrics.map((m) => (
          <div key={m} className="reading-line" role="toolbar" aria-label={metricNames[m] + ' by date'}>
            <span>{metricNames[m]}</span>
            {days.map((day, i) => {
              const v = reading(values[i], m)
              const marks = labels[m]
              const name = v?.label ?? 'Unrated'
              return (
                <Button
                  key={day}
                  variant="ghost"
                  title={name}
                  tabIndex={date === day ? 0 : -1}
                  aria-label={
                    metricNames[m] + ', ' + displayDay(day, { day: 'numeric', month: 'short' }) + ', ' + name
                  }
                  className={cn(date === day && 'current')}
                  onClick={() => week.selectDay(day, m, true)}
                  onKeyDown={(e) => navigate(e, i)}
                >
                  {v ? (
                    <span aria-hidden className="rating-meter">
                      {marks.map((label, j) => (
                        <i key={label} className={cn(j <= v.fraction * (marks.length - 1) && 'on')} />
                      ))}
                    </span>
                  ) : (
                    '–'
                  )}
                </Button>
              )
            })}
          </div>
        ))}
      </div>
    </section>
  )
}

const prompts = {
  overall: 'How was your day?',
  sleep: 'Sleep quality (last night)',
  stress: 'Stress level',
  bloating: 'Bloating',
}

function WeekEditor({ week, state, render, defaults }: WeekProps) {
  const { date, today } = week
  const { current, visible, update, fivePoint } = state
  const scales = fivePoint ? labels : legacyLabels
  const [section, edit] = useState<CardId | null>(null)
  const editor = useRef<HTMLDivElement>(null)
  const inspect = useSearchParams().get('inspect')
  const rows = useRef(new Map<CardId, HTMLButtonElement>())
  function open(id: CardId | null) {
    if (id && state.isCardCollapsed(id)) state.toggleCardCollapsed(id)
    edit(id)
    requestAnimationFrame(() => {
      if (id) editor.current?.querySelector('h2')?.focus()
      else if (section) rows.current.get(section)?.focus()
    })
  }
  useEffect(() => {
    if (!inspect || !metrics.some((m) => m === inspect)) return
    const node = editor.current
    const field = Array.from(node?.querySelectorAll<HTMLElement>('[data-field]') ?? []).find(
      (n) => n.dataset.field === inspect,
    )
    const target =
      field?.querySelector<HTMLInputElement>('input:checked') ??
      field?.querySelector<HTMLInputElement>('input')
    if (matchMedia('(max-width:960px)').matches) node?.scrollIntoView({ block: 'start' })
    ;(target ?? node?.querySelector('h2'))?.focus({ preventScroll: true })
  }, [inspect, date])
  const summaries: Partial<Record<CardId, string>> = {
    food: state.photos
      .map((p) => p.label)
      .filter(Boolean)
      .join(', '),
    notes: current.notes,
    gut: current.stool_status === 'none' ? 'Skipped' : (current.stool_status ?? ''),
    medications: current.medications.map((d) => d.key).join(', '),
    supplements: current.supplements.split(',').join(', '),
    symptoms: Object.keys(current.symptoms_json).join(', '),
  }
  return (
    <div className="week-editor" ref={editor}>
      <div className="week-day-title">
        <h2 tabIndex={-1}>{displayDay(date, { day: 'numeric', weekday: 'long', month: 'short' })}</h2>
        <SaveStatus state={state} />
      </div>
      {defaults}
      {section ? (
        <>
          <Button className="all-sections" variant="ghost" onClick={() => open(null)}>
            <ArrowLeft />
            All sections
          </Button>
          <section className="entry-part">{render[section]()}</section>
          <Button onClick={() => open(null)} className="journal-primary">
            Done
          </Button>
        </>
      ) : (
        <>
          <div className="week-fast">
            {visible
              .flatMap((id) => metrics.filter((m) => (m === 'bloating' ? 'gut' : 'wellbeing') === id))
              .map((m) => {
                const key = m === 'sleep' ? 'sleep_quality' : m
                return (
                  <ScaleInput
                    key={m}
                    field={m}
                    label={prompts[m]}
                    value={current[key]}
                    onChange={(v) => update({ [key]: Number(v) })}
                    options={scales[m].map((label, i) => ({ label, value: i + (m === 'bloating' ? 0 : 1) }))}
                  />
                )
              })}
          </div>
          <div className="week-links">
            {visible.map((id) => (
              <Button
                variant="ghost"
                key={id}
                onClick={() => open(id)}
                ref={(el) => {
                  if (el) rows.current.set(id, el)
                  else rows.current.delete(id)
                }}
              >
                {sectionNames[id]}
                <span>{summaries[id]}</span>
                <ChevronRight />
              </Button>
            ))}
            {!visible.length && (
              <Link href="/customize/reorder">
                Choose sections
                <ChevronRight size={16} />
              </Link>
            )}
            <Link href={'/history/' + date}>
              Review entry
              <ChevronRight size={16} />
            </Link>
            {date !== today && (
              <Link href="/checkin">
                Return to today
                <ChevronRight size={16} />
              </Link>
            )}
          </div>
        </>
      )}
    </div>
  )
}

export function WeekView(props: WeekProps) {
  const { week } = props
  return (
    <section className="book-week">
      <Link className="back-day" href={week.toggle}>
        <ArrowLeft size={16} />
        Back to day
      </Link>
      <div className="week-title">
        <h1 className="page-heading">{week.end === week.today ? 'This week' : 'Week overview'}</h1>
        <WeekArrows week={week} />
      </div>
      <div className="week-grid">
        <div className="week-inspector">
          <div className="metric-options" role="group" aria-label="Weekly measure">
            {metrics.map((m) => (
              <Button
                key={m}
                variant="ghost"
                aria-pressed={m === week.metric}
                onClick={() => week.setMetric(m)}
              >
                {metricNames[m]}
              </Button>
            ))}
          </div>
          <WeekPlot week={week} />
          <Ratings week={week} />
        </div>
        <WeekEditor {...props} />
      </div>
    </section>
  )
}
