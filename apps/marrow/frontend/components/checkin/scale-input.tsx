'use client'

import { useId } from 'react'
import { cn } from '@f0rge/ui'
import { Horizon } from './horizon'
import './journal-fields.css'

// Maximum label length for a segmented control segment.
// Longest current label is 9 chars ("Very Poor" / "Very Good"), 3-char buffer
// for future labels. Beyond 12 chars the segment columns become too narrow at
// typical card widths (~340–420px) — use a different component instead.
export const MAX_SCALE_LABEL_LENGTH = 12

// Segmented controls cap at 5 options (raised from 4 for v4's 5-point core
// scales). Keep labels short — five columns at ~70px each on a 390px phone
// only work with short labels; six+ columns would not.
export const MAX_SCALE_OPTIONS = 5

interface ScaleOption {
  value: number | string
  label: string
}

interface ScaleInputProps {
  label: string
  options: ScaleOption[]
  value: number | string | null
  onChange: (value: number | string) => void
  description?: string
  featured?: boolean
  field?: string
}

/**
 * Dev-only guard. Throws with a precise message so the caller can fix the data
 * rather than silently degrading the UI. No-ops in production.
 */
function assertValidScaleOptions(options: ScaleOption[]): void {
  if (process.env.NODE_ENV === 'production') return

  if (options.length > MAX_SCALE_OPTIONS) {
    throw new Error(
      `ScaleInput: received ${options.length} options but the maximum is ${MAX_SCALE_OPTIONS}. ` +
        `Use a different component for more options.`,
    )
  }

  for (const option of options) {
    if (option.label.length > MAX_SCALE_LABEL_LENGTH) {
      throw new Error(
        `ScaleInput: label "${option.label}" is ${option.label.length} chars, ` +
          `which exceeds MAX_SCALE_LABEL_LENGTH (${MAX_SCALE_LABEL_LENGTH}). ` +
          `Shorten the label or use a different component.`,
      )
    }
  }
}

export function ScaleInput({
  label,
  options,
  value,
  onChange,
  description,
  featured,
  field,
}: ScaleInputProps) {
  assertValidScaleOptions(options)
  const name = useId()
  return (
    <fieldset className="rating" data-field={field}>
      <legend>{label}</legend>
      {description && <p className="text-sm text-muted-foreground">{description}</p>}
      <div
        className={cn('segments', featured && 'horizons')}
        style={{ gridTemplateColumns: `repeat(${options.length}, minmax(0, 1fr))` }}
      >
        {options.map((option, i) => (
          <label className={cn('option', value === option.value && 'chosen')} key={option.value}>
            <input
              type="radio"
              className="sr-only"
              name={name}
              value={option.value}
              checked={value === option.value}
              onChange={() => onChange(option.value)}
            />
            {featured && <Horizon level={options.length === 3 ? 2 * i : i} />}
            <span>{option.label}</span>
          </label>
        ))}
      </div>
    </fieldset>
  )
}
