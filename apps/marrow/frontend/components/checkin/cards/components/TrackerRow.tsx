'use client'

import { Button, Stepper, cn } from '@f0rge/ui'
import { Archive } from 'lucide-react'
import { ICON_COMPONENT_MAP } from './IconPicker'
import type { Tracker } from '@/lib/api/types'
import styles from './TrackerRow.module.css'

interface TrackerRowProps {
  tracker: Tracker
  value: number | null
  onChange: (v: number) => void
  max?: number
  onArchive?: () => void
  archived?: boolean
  onRestore?: () => void
}

function TrackerName({ tracker }: { tracker: Tracker }) {
  const icon = tracker.icon?.toLowerCase()
  const Icon = icon && Object.hasOwn(ICON_COMPONENT_MAP, icon) ? ICON_COMPONENT_MAP[icon] : null
  const unit = tracker.unit?.trim()
  const showUnit = unit && !tracker.name.toLowerCase().includes(unit.toLowerCase())
  return (
    <span className={styles.label}>
      {Icon ? <Icon aria-hidden size={16} /> : tracker.icon && <span aria-hidden>{tracker.icon}</span>}
      <span>
        {tracker.name}
        {showUnit && <small> ({unit})</small>}
      </span>
    </span>
  )
}

function Counter({ tracker, value, onChange, max = 99 }: TrackerRowProps) {
  const missing = value === null
  return (
    <div
      role="group"
      aria-label={tracker.name + (missing ? ', not recorded' : ', ' + value)}
      className={cn(styles.counter, missing && styles.unset)}
    >
      {missing && (
        <Button
          className={styles.zero}
          type="button"
          variant="ghost"
          aria-label={'Record zero for ' + tracker.name}
          onClick={(event) => {
            // The zero action disappears after saving. Keep keyboard focus on the same row.
            if (event.detail === 0) {
              event.currentTarget.nextElementSibling
                ?.querySelector<HTMLButtonElement>('button:last-child')
                ?.focus({ preventScroll: true })
            }
            onChange(0)
          }}
        >
          Record zero
        </Button>
      )}
      <Stepper
        size="compact"
        min={0}
        max={max}
        label={tracker.name}
        value={value ?? 0}
        onChange={(next) => onChange(Math.min(max, Math.max(0, next)))}
      />
    </div>
  )
}

export function TrackerRow({
  tracker,
  value,
  onChange,
  max,
  onArchive,
  archived = false,
  onRestore,
}: TrackerRowProps) {
  if (archived) {
    return (
      <li className={styles.row}>
        <span className="text-muted-foreground line-through">
          <TrackerName tracker={tracker} />
        </span>
        {onRestore && (
          <Button type="button" variant="ghost" onClick={onRestore}>
            Restore
          </Button>
        )}
      </li>
    )
  }

  return (
    <li className={cn(styles.row, tracker.kind === 'binary' && 'confirm-day')}>
      <TrackerName tracker={tracker} />
      {tracker.kind === 'binary' ? (
        <div role="group" aria-label={tracker.name}>
          {['No', 'Yes'].map((answer, index) => (
            <Button
              key={answer}
              type="button"
              variant="ghost"
              aria-pressed={value === index}
              aria-label={tracker.name + ': ' + answer}
              onClick={() => {
                if (value !== index) onChange(index)
              }}
            >
              {answer}
            </Button>
          ))}
        </div>
      ) : (
        <Counter {...{ tracker, value, onChange, max }} />
      )}
      {onArchive && (
        <Button
          type="button"
          variant="ghost"
          size="icon"
          onClick={onArchive}
          aria-label={'Archive ' + tracker.name}
        >
          <Archive size={16} />
        </Button>
      )}
    </li>
  )
}
