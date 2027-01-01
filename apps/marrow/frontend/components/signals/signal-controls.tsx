'use client'

import { CalendarDays, ChevronLeft, ChevronRight } from 'lucide-react'
import { Button, Input, Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@f0rge/ui'
import { shift, valid } from '@/lib/signals/calendar'

export function SignalsLoading() {
  return (
    <div role="status" aria-label="Loading signals" className="signal-loading motion-safe:animate-pulse">
      <div className="mb-8 h-14 rounded-full bg-muted" />
      <div className="grid gap-8 sm:grid-cols-[1.65fr_1fr]">
        <div className="h-52 rounded-2xl bg-muted" />
        <div className="h-32 rounded-2xl bg-muted" />
      </div>
    </div>
  )
}

interface PickerProps {
  options: { id: string; name: string }[]
  current: string
  label: string
  pick: (value: string) => void
}
export function Picker({ options, current, label, pick }: PickerProps) {
  const value = options.find((o) => o.id === current)?.name
  return (
    <div className="pattern-picker">
      <span>{label}</span>
      <Select
        value={current}
        onValueChange={(v) => {
          if (v !== null) pick(v)
        }}
      >
        <SelectTrigger aria-label={label}>
          <SelectValue>{value}</SelectValue>
        </SelectTrigger>
        <SelectContent className="w-max max-w-[min(90vw,340px)]">
          {options.map((o) => (
            <SelectItem key={o.id} value={o.id} className="min-h-10 whitespace-normal [overflow-wrap:anywhere]">
              {o.name}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  )
}

export function Interval({
  label,
  options,
  size,
  pick,
}: {
  label: string
  options: number[]
  size: number
  pick: (v: number) => void
}) {
  return (
    <div className="interval" role="group" aria-label={label}>
      {options.map((n) => (
        <Button variant="ghost" key={n} aria-pressed={size === n} onClick={() => pick(n)}>
          {n} days
        </Button>
      ))}
    </div>
  )
}

export function DayControls({
  date,
  last,
  first,
  pick,
}: {
  date: string
  last: string
  first?: string
  pick: (v: string) => void
}) {
  return (
    <div className="date-arrows">
      {!first && date !== last && (
        <Button variant="ghost" className="soft-link" onClick={() => pick(last)}>
          Today
        </Button>
      )}
      <Button
        variant="ghost"
        aria-label="Previous day"
        disabled={date === (first ?? '1001-01-01')}
        onClick={() => pick(shift(date, -1))}
      >
        <ChevronLeft />
      </Button>
      {!first && (
        <label className="evidence-calendar">
          <CalendarDays size={18} />
          <span className="sr-only">Choose a date</span>
          <Input
            type="date"
            min="1001-01-01"
            max={last}
            value={date}
            onClick={(event) => {
              try {
                event.currentTarget.showPicker?.()
              } catch (error) {
                if (!(error instanceof DOMException)) throw error
              }
            }}
            onChange={(event) => {
              const value = event.currentTarget.value
              if (valid(value, last)) pick(value)
            }}
          />
        </label>
      )}
      <Button variant="ghost" aria-label="Next day" disabled={date === last} onClick={() => pick(shift(date, 1))}>
        <ChevronRight />
      </Button>
    </div>
  )
}
