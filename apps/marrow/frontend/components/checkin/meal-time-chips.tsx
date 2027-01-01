'use client'

import { useEffect, useId, useState } from 'react'
import { Button, formatLocalDate } from '@f0rge/ui'
import { TextInput } from '@f0rge/ui/forms'
import { mealClock } from './meal-draft'
import styles from './meal-logging.module.css'

interface MealTimeFieldProps {
  date: string
  value: string
  onChange: (time: string) => void
  error?: string
  id?: string
}

export function mealTimeShortcuts(date: string, now: Date) {
  return [0, 1, 2, 3].filter((hours) => formatLocalDate(new Date(now.getTime() - hours * 3_600_000)) === date)
}

export function MealTimeField({ date, value, onChange, error, id = 'meal-time' }: MealTimeFieldProps) {
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    const timer = window.setInterval(() => setNow(new Date()), 60_000)
    return () => window.clearInterval(timer)
  }, [])
  const shortcuts = mealTimeShortcuts(date, now)
  const [offset, setOffset] = useState<number>()
  return (
    <div className={styles.when}>
      <TextInput id={id} type="time" label="Meal time" value={value}
        error={error} onChange={(event) => {
          setOffset(undefined)
          onChange(event.currentTarget.value)
        }} />
      {shortcuts.length > 0 && <div role="group" aria-label="Meal time shortcuts" className={styles.presets}>
        {shortcuts.map((hours) => (
          <Button type="button" variant="ghost" key={hours} aria-pressed={hours === offset}
            onClick={() => {
              const instant = new Date(Date.now() - hours * 3_600_000)
              if (formatLocalDate(instant) !== date) {
                setNow(new Date())
                return
              }
              setOffset(hours)
              onChange(mealClock(instant))
            }}>
            {hours ? `${hours}h ago` : 'Now'}
          </Button>
        ))}
      </div>}
    </div>
  )
}

interface MealTimeChipsProps {
  value: Date | null
  onChange: (date: Date) => void
  referenceDate?: Date
}

export function MealTimeChips({ value, onChange, referenceDate }: MealTimeChipsProps) {
  const id = useId()
  return <MealTimeField id={id} date={formatLocalDate(referenceDate ?? value ?? new Date())} value={value ? mealClock(value) : ''} onChange={(clock) => {
    if (!clock) return
    const [hours, minutes] = clock.split(':').map(Number)
    const time = new Date(referenceDate ?? value ?? new Date())
    time.setHours(hours, minutes, 0, 0)
    onChange(time)
  }} />
}
