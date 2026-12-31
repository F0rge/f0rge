'use client'

import { useState, type FormEvent } from 'react'
import { Button, FetchError, formatLocalDate } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { TextInput } from '@f0rge/ui/forms'
import { useNOf1, useUpdateNOf1 } from '@/lib/api/hooks'
import { display } from '@/lib/signals/calendar'

const fields = [
  ['change', 'What varies naturally?', 'Change'],
  ['start', 'Start date', 'Start'],
  ['watch_field', 'What will you track?', 'Watch'],
  ['stop_rule', 'When will you stop?', 'Stop rule'],
] as const

// The API has one active plan per person, independent of any question.
export function NOf1Card() {
  const { data: slot, isPending, isError, refetch } = useNOf1()
  const update = useUpdateNOf1()
  const [editing, setEditing] = useState(false)
  const [error, warn] = useState('')
  const [plan, setPlan] = useState({ change: '', start: '', watch_field: '', stop_rule: '' })
  function open() {
    setPlan({
      change: slot?.change ?? '',
      start: slot?.start ?? formatLocalDate(new Date()),
      watch_field: slot?.watch_field ?? '',
      stop_rule: slot?.stop_rule ?? '',
    })
    warn('')
    setEditing(true)
  }
  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const value = (key: keyof typeof plan) => plan[key].trim()
    if (fields.some(([key]) => !value(key))) {
      warn('Complete all four fields to save your observation plan.')
      return
    }
    try {
      await update.mutateAsync({
        change: value('change'),
        start: value('start'),
        watch_field: value('watch_field'),
        stop_rule: value('stop_rule'),
      })
      setEditing(false)
    } catch (err) {
      handleMutationError(err, 'Couldn’t save your observation plan.')
    }
  }
  return (
    <section>
      <h2>Observation plan</h2>
      {isPending ? (
        <p role="status">Loading your plan…</p>
      ) : isError ? (
        <FetchError message="Couldn’t load your observation plan." onRetry={() => void refetch()} />
      ) : editing ? (
        <form onSubmit={save} onChange={() => warn('')}>
          {fields.map(([name, label]) => (
            <TextInput
              key={name}
              name={name}
              required
              label={label}
              value={plan[name]}
              onChange={(event) => setPlan({ ...plan, [name]: event.currentTarget.value })}
              type={name === 'start' ? 'date' : 'text'}
              maxLength={name === 'watch_field' ? 200 : 2000}
            />
          ))}
          {error && <p role="alert">{error}</p>}
          <div className="question-actions">
            <Button className="question-primary" type="submit" disabled={update.isPending}>
              {update.isPending ? 'Saving…' : 'Save plan'}
            </Button>
            <Button variant="ghost" type="button" disabled={update.isPending} onClick={() => setEditing(false)}>
              Cancel
            </Button>
          </div>
        </form>
      ) : (
        <>
          {slot ? (
            <dl className="question-columns">
              {fields.map(([key, , label]) => (
                <div key={key}>
                  <dt>{label}</dt>
                  <dd>
                    {key === 'start'
                      ? display(slot.start, { day: 'numeric', month: 'long', year: 'numeric' })
                      : slot[key]}
                  </dd>
                </div>
              ))}
            </dl>
          ) : (
            <p className="question-caption">Track one change at a time across your questions.</p>
          )}
          <div className="question-actions">
            <Button variant="secondary" onClick={open}>
              {slot ? 'Edit plan' : 'Add an observation plan'}
            </Button>
          </div>
        </>
      )}
    </section>
  )
}
