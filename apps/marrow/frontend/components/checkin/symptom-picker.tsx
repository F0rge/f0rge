'use client'

import { useState } from 'react'
import { Clock3, Pencil, X } from 'lucide-react'
import { Button, formatLocalDate, nowHHMM } from '@f0rge/ui'
import { Select, TextInput } from '@f0rge/ui/forms'
import type { SymptomEvent } from '@/lib/api/types'
import styles from './symptom-picker.module.css'

export function focusKeep(button: HTMLButtonElement | null) {
  button?.focus()
}

export const levels = Array.from({ length: 11 }, (_, n) => n)
const options = levels.map((n) => ({ value: String(n), label: n + '/10' }))

/** Removing a day's score and its times is one undoable change in the journal. */
export function withoutSymptom(key: string, value: Record<string, number>, events: SymptomEvent[]) {
  const scores = { ...value }
  delete scores[key]
  return { scores, events: events.filter((item) => item.key !== key) }
}

function chronological(a: SymptomEvent, b: SymptomEvent) {
  return (a.time || '24:00').localeCompare(b.time || '24:00')
}

/** Events have no server ID. Keep the original reference so reordering or undo can't overwrite a different event. */
export function saveSymptomTime(events: SymptomEvent[], next: SymptomEvent, original?: SymptomEvent) {
  if (!next.time || !/^([01]\d|2[0-3]):[0-5]\d$/.test(next.time)) {
    return { error: 'Choose a time.' }
  }
  if (original && !events.includes(original)) {
    return { error: 'This entry has changed. Cancel and select the time again.' }
  }
  if (events.some((item) => item !== original && item.key === next.key && item.time === next.time)) {
    return { error: 'There’s already an entry at this time. Edit it or choose another time.' }
  }
  const updated = events.filter((item) => item !== original)
  updated.push(next)
  return { events: updated.sort(chronological) }
}

type Editor =
  | { action: 'edit'; original?: SymptomEvent; draft: SymptomEvent; error?: string }
  | { action: 'remove'; event: SymptomEvent }

interface SymptomTimesProps {
  symptom: string
  label: string
  date: string
  score?: number
  events: SymptomEvent[]
  onEventsChange: (events: SymptomEvent[]) => void
  close: () => void
}

export function SymptomTimes({ symptom, label, date, score, events, onEventsChange, close }: SymptomTimesProps) {
  const [editor, setEditor] = useState<Editor | null>(null)
  const [all, setAll] = useState(false)
  const records = events.filter((item) => item.key === symptom).sort(chronological)
  const today = date === formatLocalDate(new Date())

  function finish() {
    setEditor(null)
    close()
  }

  function begin(): SymptomEvent {
    return { key: symptom, severity: score ?? 5, time: nowHHMM() }
  }

  function save(draft: SymptomEvent, original?: SymptomEvent) {
    const result = saveSymptomTime(events, draft, original)
    if (!result.events) {
      setEditor({ action: 'edit', draft, original, error: result.error })
      return
    }
    onEventsChange(result.events)
    setAll(true)
    finish()
  }

  if (editor?.action === 'remove') {
    const when = editor.event.time ? 'at ' + editor.event.time : 'without a time'
    return (
      <div className={styles.confirm}>
        <p role="status">Remove the {label} entry {when}?</p>
        <Button type="button" variant="outline" onClick={finish} ref={focusKeep}>Keep</Button>
        <Button type="button" variant="ghost" className={styles.danger} onClick={() => {
          onEventsChange(events.filter((item) => item !== editor.event))
          finish()
        }}>Remove time</Button>
      </div>
    )
  }

  return (
    <>
      {editor ? (
        <form
          className={styles.editor}
          aria-label={label + ' time'}
          onSubmit={(event) => {
            event.preventDefault()
            save(editor.draft, editor.original)
          }}
        >
          <TextInput
            label="Time"
            type="time"
            autoFocus
            value={editor.draft.time ?? ''}
            onChange={(event) => setEditor({
              ...editor, draft: { ...editor.draft, time: event.currentTarget.value }, error: undefined,
            })}
          />
          <Select
            label="Severity"
            allowDeselect={false}
            data={options}
            value={String(editor.draft.severity)}
            onChange={(level) => {
              if (level !== null) setEditor({ ...editor, draft: { ...editor.draft, severity: Number(level) } })
            }}
          />
          {editor.error && <p role="alert">{editor.error}</p>}
          <div className={styles.actions}>
            <Button type="button" variant="ghost" onClick={finish}>Cancel</Button>
            <Button type="submit" className="journal-primary">Save time</Button>
          </div>
        </form>
      ) : score !== undefined && (
        <div className={styles.quick}>
          {today && (
            <Button type="button" variant="ghost" onClick={() => save(begin())}>
              <Clock3 size={15} aria-hidden />Log now
            </Button>
          )}
          <Button type="button" variant="ghost" onClick={() => setEditor({ action: 'edit', draft: begin() })}>
            {today ? 'Choose time' : 'Log a time'}
          </Button>
        </div>
      )}
      {records.slice(0, all ? undefined : 3).map((item, index) => {
        const when = item.time ? 'at ' + item.time : 'without a time'
        return (
          <div className={styles.event} key={`${item.time}-${index}`}>
            <Button
              type="button"
              variant="ghost"
              aria-label={`Edit ${label} ${when} ${item.severity}/10`}
              onClick={() => setEditor({ action: 'edit', original: item, draft: item })}
            >
              <span>{item.time || 'No time'}</span>
              <span>{item.severity}/10</span>
              <Pencil size={14} />
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={`Remove ${label} ${when}`}
              onClick={() => setEditor({ action: 'remove', event: item })}
            >
              <X size={15} />
            </Button>
          </div>
        )
      })}
      {!all && records.length > 3 && (
        <Button type="button" variant="ghost" className={styles.more} onClick={() => setAll(true)}>
          Show all {records.length} times
        </Button>
      )}
    </>
  )
}
