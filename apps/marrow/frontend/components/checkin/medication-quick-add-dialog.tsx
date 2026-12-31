'use client'

import { useState, type FormEvent } from 'react'
import { Button } from '@f0rge/ui'
import { TextInput, Select } from '@f0rge/ui/forms'
import type { MedicationIntake, MedicationCatalogItem } from '@/lib/api/types'
import styles from './medication-intakes.module.css'

type Result = { error: string; items?: never } | { items: MedicationIntake[]; error?: never }

export function saveIntake(value: MedicationIntake[], index: number | null, draft: MedicationIntake): Result {
  const { key, time } = draft
  if (!time || !/^([01]\d|2[0-3]):[0-5]\d$/.test(time)) return { error: 'Enter the time you took it.' }
  if (value.some((other, i) => i !== index && other.key === key && other.time === time)) {
    return { error: 'This medication is already recorded at this time.' }
  }
  const updated = [...value]
  updated[index ?? value.length] = {
    key,
    time,
    dose: draft.dose?.trim() || undefined,
    reason: draft.reason?.trim() || undefined,
  }
  updated.sort((a, b) => (a.time || '99:99').localeCompare(b.time || '99:99'))
  return { items: updated }
}

interface Props {
  initial: MedicationIntake
  index: number | null
  catalog: MedicationCatalogItem[]
  value: MedicationIntake[]
  save: (items: MedicationIntake[]) => void
  close: () => void
}

// Each new selection mounts its own local draft. Opening an earlier intake
// keeps its original time, including a blank when it was never supplied.
export function MedicationIntakeEditor({ initial, index, catalog, value, save, close }: Props) {
  const [draft, setDraft] = useState(initial)
  const [confirm, ask] = useState(false)
  const [error, warn] = useState('')
  const originalName = catalog.find((c) => c.key === initial.key)?.label ?? initial.key
  const options = catalog.filter((c) => !c.archived).map((c) => ({ label: c.label, value: c.key }))
  if (!options.some((o) => o.value === initial.key)) options.unshift({ label: originalName, value: initial.key })
  const stale =
    index !== null &&
    (['key', 'time', 'dose', 'reason'] as const).some(
      (field) => (value[index]?.[field] ?? '') !== (initial[field] ?? ''),
    )

  function update(patch: Partial<MedicationIntake>) {
    setDraft({ ...draft, ...patch })
    if (patch.key || patch.time !== undefined) warn('')
  }
  function submit(event: FormEvent) {
    event.preventDefault()
    if (confirm || stale) return
    const result = saveIntake(value, index, draft)
    if (result.items) save(result.items)
    else warn(result.error)
  }

  return (
    <form
      className={styles.editor}
      aria-label="Medication intake"
      onSubmit={submit}
      noValidate
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || event.defaultPrevented) return
        if (event.target instanceof HTMLElement && event.target.getAttribute('aria-expanded') === 'true') return
        event.preventDefault()
        if (confirm) ask(false)
        else close()
      }}
    >
      {options.length === 1 ? (
        <h3>{originalName}</h3>
      ) : (
        <Select
          aria-label="Medication"
          data={options}
          allowDeselect={false}
          className={styles.choice}
          value={draft.key}
          disabled={confirm}
          onChange={(key) => {
            if (key) update({ key })
          }}
        />
      )}
      <div className={styles.fields}>
        <TextInput
          autoFocus
          label="Amount taken (optional)"
          maxLength={60}
          value={draft.dose ?? ''}
          disabled={confirm}
          onChange={(e) => update({ dose: e.currentTarget.value })}
        />
        <TextInput
          type="time"
          label="Time"
          required
          withAsterisk={false}
          error={error || undefined}
          disabled={confirm}
          value={draft.time ?? ''}
          onChange={(e) => update({ time: e.currentTarget.value })}
        />
      </div>
      <TextInput
        label="Reason (optional)"
        maxLength={120}
        value={draft.reason ?? ''}
        disabled={confirm}
        onChange={(e) => update({ reason: e.currentTarget.value })}
      />
      {stale ? (
        <div role="alert">
          This intake changed.{' '}
          <Button type="button" variant="ghost" onClick={close}>
            Return to the list
          </Button>
        </div>
      ) : confirm ? (
        <div className={styles.actions}>
          <p role="alert">
            Remove this {originalName} entry{initial.time ? ' at ' + initial.time : ''}?
          </p>
          <Button type="button" autoFocus variant="ghost" onClick={() => ask(false)}>
            Keep
          </Button>
          <Button
            type="button"
            variant="ghost"
            className={styles.danger}
            onClick={() => save(value.filter((_, i) => i !== index))}
          >
            Remove intake
          </Button>
        </div>
      ) : (
        <div className={styles.actions}>
          {index !== null && (
            <Button type="button" className={styles.danger} variant="ghost" onClick={() => ask(true)}>
              Remove
            </Button>
          )}
          <Button type="button" variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button type="submit" className={styles.primary}>
            Save intake
          </Button>
        </div>
      )}
    </form>
  )
}
