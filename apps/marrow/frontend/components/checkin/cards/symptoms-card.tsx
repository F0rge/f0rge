'use client'

import { useId, useRef, useState } from 'react'
import Link from 'next/link'
import { Check } from 'lucide-react'
import { Button, Card, CardContent, FetchError, cn } from '@f0rge/ui'
import { useSymptomCatalog } from '@/lib/api/hooks'
import type { SymptomEvent } from '@/lib/api/types'
import { SymptomTimes, focusKeep, levels, withoutSymptom } from '@/components/checkin/symptom-picker'
import { CheckinCardHeader } from '@/components/checkin/checkin-card-header'
import type { CheckinCardCollapseProps } from '@/components/checkin/checkin-card-collapse'
import '../journal-fields.css'
import styles from '../symptom-picker.module.css'

interface SymptomPickerProps {
  date: string
  value: Record<string, number>
  onChange: (value: Record<string, number>, events?: SymptomEvent[]) => void
  events: SymptomEvent[]
  onEventsChange: (events: SymptomEvent[]) => void
}

function DailySeverity({ label, score, select }: {
  label: string
  score: number
  select: (level: number) => void
}) {
  const name = useId()
  return (
    <fieldset className={cn('rating', styles.severity)}>
      <legend className="sr-only">{label} daily severity</legend>
      <div className="segments">
        {levels.map((level) => (
          <label key={level} className={cn('option', score === level && 'chosen')}>
            <input
              type="radio"
              name={name}
              value={level}
              className="sr-only"
              checked={score === level}
              onChange={() => select(level)}
            />
            {level}
          </label>
        ))}
      </div>
    </fieldset>
  )
}

type SymptomProps = SymptomPickerProps & { symptom: string; label: string }

function SymptomRow({ date, value, onChange, events, onEventsChange, symptom, label }: SymptomProps) {
  const [confirm, setConfirm] = useState(false)
  const heading = useRef<HTMLButtonElement>(null)
  const score = Object.hasOwn(value, symptom) ? value[symptom] : undefined
  const recorded = events.some((item) => item.key === symptom)

  function close() {
    setConfirm(false)
    heading.current?.focus({ preventScroll: true })
  }

  function remove() {
    const next = withoutSymptom(symptom, value, events)
    onChange(next.scores, next.events)
    close()
  }

  function select(level: number) {
    onChange({ ...value, [symptom]: level })
  }

  function toggle() {
    if (score === undefined) select(5)
    else if (!recorded) remove()
    else setConfirm(!confirm)
  }

  return (
    <section className={styles.row} aria-label={label}>
      <Button
        className={styles.heading}
        variant="ghost"
        type="button"
        ref={heading}
        aria-pressed={score !== undefined}
        onClick={toggle}
      >
        <span className={styles.check} aria-hidden>{score !== undefined && <Check size={14} />}</span>
        {label}
        {score !== undefined && <strong>{score}/10</strong>}
      </Button>
      {confirm ? (
        <div className={styles.confirm}>
          <p role="status">Remove the score for {label} and all its times for this day?</p>
          <Button type="button" variant="outline" onClick={close} ref={focusKeep}>Keep</Button>
          <Button type="button" variant="ghost" className={styles.danger} onClick={remove}>Remove symptom</Button>
        </div>
      ) : (score !== undefined || recorded) && (
        <div className={styles.detail}>
          {score !== undefined && <DailySeverity label={label} score={score} select={select} />}
          <SymptomTimes
            date={date}
            symptom={symptom}
            label={label}
            score={score}
            events={events}
            onEventsChange={onEventsChange}
            close={close}
          />
        </div>
      )}
    </section>
  )
}

function SymptomPicker(props: SymptomPickerProps) {
  const catalog = useSymptomCatalog(true)
  if (catalog.isError) {
    return <FetchError message="Could not load symptoms." onRetry={() => catalog.refetch()} />
  }
  if (!catalog.data) return <div className="h-14 animate-pulse rounded-lg bg-muted" />
  const saved = new Set([...Object.keys(props.value), ...props.events.map((event) => event.key)])
  const active = catalog.data.filter((item) => !item.archived || saved.has(item.key))
  if (!active.length) return <Link className={styles.choose} href="/customize/symptoms">Choose symptoms</Link>

  return (
    <div className={styles.list}>
      <p>Rate the whole day from 0 to 10. Add times if the severity changed.</p>
      {active.map(({ key, label }) => (
        <SymptomRow key={props.date + key} symptom={key} label={label} {...props} />
      ))}
    </div>
  )
}

type SymptomsCardProps = SymptomPickerProps & CheckinCardCollapseProps

export function SymptomsCard({ collapsed, onToggleCollapsed, ...picker }: SymptomsCardProps) {
  return (
    <Card className="h-full">
      <CheckinCardHeader
        title="Symptoms"
        tier="custom"
        collapsed={collapsed}
        onToggleCollapsed={onToggleCollapsed}
      />
      {!collapsed && (
        <CardContent>
          <SymptomPicker {...picker} />
        </CardContent>
      )}
    </Card>
  )
}
