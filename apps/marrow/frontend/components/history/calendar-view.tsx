'use client'

import { useLayoutEffect, useRef } from 'react'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import { Button, formatDisplayDate } from '@f0rge/ui'
import { keyTarget, localDay, shiftMonth } from './calendar-date'

interface CalendarViewProps {
  selected: string
  today: string
  recorded: Set<string>
  select: (date: string) => void
}

export function CalendarView({ selected, today, recorded, select }: CalendarViewProps) {
  const grid = useRef<HTMLDivElement>(null)
  const pendingDate = useRef<string | null>(null)
  const month = selected.slice(0, 7)
  const start = localDay(month + '-01')
  const length = new Date(start.getFullYear(), start.getMonth() + 1, 0).getDate()
  const offset = (start.getDay() + 6) % 7

  useLayoutEffect(() => {
    if (pendingDate.current !== selected) return
    pendingDate.current = null
    grid.current?.querySelector<HTMLButtonElement>('[aria-pressed=true]')?.focus()
  }, [selected])

  return (
    <section className="min-w-0" data-tour="history-calendar">
      <div className="history-month">
        <h2 aria-live="polite">{start.toLocaleDateString('en-GB', { month: 'long', year: 'numeric' })}</h2>
        <div className="flex items-center">
          <Button variant="ghost" aria-label="Previous month" onClick={() => select(shiftMonth(selected, -1, today))}>
            <ChevronLeft />
          </Button>
          <Button variant="ghost" aria-label="Next month" disabled={month === today.slice(0, 7)}
            onClick={() => select(shiftMonth(selected, 1, today))}><ChevronRight /></Button>
        </div>
      </div>
      <span className="sr-only" id="date-instructions">
        Use the arrow keys to move by day or week. Page Up and Page Down change the month.
      </span>
      <div className="history-calendar" ref={grid} role="group" aria-label="Choose a date" aria-describedby="date-instructions">
        {['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'].map(w => <span key={w}>{w}</span>)}
        {Array.from({ length: offset }, (_, i) => <i key={i} />)}
        {Array.from({ length }, (_, i) => {
          const day = month + '-' + String(i + 1).padStart(2, '0')
          const entered = recorded.has(day)
          return (
            <Button type="button" variant="ghost" key={day} aria-pressed={day === selected}
              aria-current={day === today ? 'date' : undefined} disabled={day > today}
              aria-label={formatDisplayDate(day) + (entered ? ', recorded' : '')}
              tabIndex={day === selected ? 0 : -1} onClick={() => { pendingDate.current = null; select(day) }}
              onKeyDown={event => {
                if (event.altKey || event.metaKey || event.ctrlKey) return
                const current = pendingDate.current ?? day
                const next = keyTarget(event.key, current, today)
                if (!next) return
                event.preventDefault()
                if (next === current) return
                pendingDate.current = next
                select(next)
              }}>
              {i + 1}{entered && <i />}
            </Button>
          )
        })}
      </div>
      <p className="history-key"><i />Recorded entry</p>
    </section>
  )
}
