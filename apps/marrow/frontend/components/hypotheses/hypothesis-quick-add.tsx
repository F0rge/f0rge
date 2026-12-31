'use client'

import { useState, type FormEvent } from 'react'
import { Button } from '@f0rge/ui'
import { Select, TextInput, Textarea } from '@f0rge/ui/forms'
import { handleMutationError } from '@f0rge/ui/api'
import { useCreateHypothesis, useUpdateHypothesis } from '@/lib/api/hooks'
import type { Hypothesis, HypothesisStatus } from '@/lib/api/types'
import { slugFromTitle } from '@/lib/signals/questions'

export const statuses = [
  { value: 'live', label: 'Live' },
  { value: 'weakening', label: 'Weakening' },
  { value: 'parked', label: 'Parked' },
  { value: 'killed', label: 'Killed' },
] satisfies { value: HypothesisStatus; label: string }[]

const notes = [
  ['kill_test', 'What would change your mind?'],
  ['last_evidence', 'Latest observation'],
  ['next_move', 'Next step'],
  ['cite', 'Reference'],
] as const

interface Props {
  original?: Hypothesis
  rows: Hypothesis[]
  close: () => void
}

export function HypothesisQuickAdd({ original, rows, close }: Props) {
  const create = useCreateHypothesis()
  const edit = useUpdateHypothesis()
  const [title, setTitle] = useState(original?.title ?? '')
  const [customSlug, setSlug] = useState(original?.slug)
  const [status, setStatus] = useState<HypothesisStatus>(original?.status ?? 'live')
  const [layer, setLayer] = useState(original?.layer?.toString() ?? 'none')
  const [answers, setAnswers] = useState(() => ({
    kill_test: original?.kill_test ?? '',
    last_evidence: original?.last_evidence ?? '',
    next_move: original?.next_move ?? '',
    cite: original?.cite ?? '',
  }))
  const [error, warn] = useState('')
  const slug = customSlug ?? slugFromTitle(title)
  const saving = create.isPending || edit.isPending
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!title.trim() || !/^[a-z0-9][a-z0-9-]{0,62}$/.test(slug)) {
      warn('Enter a question and a short name using lowercase letters, numbers and hyphens.')
      return
    }
    if (rows.some((row) => row.id !== original?.id && row.slug === slug)) {
      warn('Choose another short name. This one is already in use.')
      return
    }
    const note = (key: keyof typeof answers) => answers[key].trim() || null
    const level: Hypothesis['layer'] = layer === '1' ? 1 : layer === '2' ? 2 : null
    const data = {
      title: title.trim(),
      layer: level,
      status,
      kill_test: note('kill_test'),
      last_evidence: note('last_evidence'),
      next_move: note('next_move'),
      cite: note('cite'),
    }
    try {
      if (original) await edit.mutateAsync({ id: original.id, data })
      else await create.mutateAsync({ ...data, slug })
      close()
    } catch (err) {
      handleMutationError(err, 'Couldn’t save your question.')
    }
  }
  return (
    <form onSubmit={submit} onChange={() => warn('')}>
      <h2>{original ? 'Edit question' : 'New question'}</h2>
      <TextInput
        required
        label="Question"
        placeholder="Do better nights precede good days?"
        value={title}
        onChange={(e) => setTitle(e.currentTarget.value)}
        maxLength={200}
      />
      <TextInput
        required
        label="Short name"
        placeholder="Generated from the question"
        disabled={!!original}
        value={slug}
        onChange={(e) => setSlug(e.currentTarget.value.toLowerCase())}
        maxLength={63}
      />
      <div className="question-columns">
        <Select
          label="Status"
          data={statuses}
          value={status}
          allowDeselect={false}
          onChange={(v) => {
            const chosen = statuses.find((s) => s.value === v)
            if (chosen) setStatus(chosen.value)
          }}
        />
        <Select
          label="Layer"
          data={[
            { value: 'none', label: 'None' },
            { value: '1', label: 'Layer 1' },
            { value: '2', label: 'Layer 2' },
          ]}
          value={layer}
          allowDeselect={false}
          onChange={(v) => setLayer(v ?? 'none')}
        />
      </div>
      {notes.map(([key, label]) => (
        <Textarea
          key={key}
          label={label}
          name={key}
          value={answers[key]}
          onChange={(event) => setAnswers({ ...answers, [key]: event.currentTarget.value })}
          autosize
          minRows={1}
          maxRows={6}
          maxLength={key === 'cite' ? 2000 : 4000}
        />
      ))}
      {error && <p role="alert">{error}</p>}
      <div className="question-actions">
        <Button className="question-primary" type="submit" disabled={saving}>
          {saving ? 'Saving…' : 'Save question'}
        </Button>
        <Button type="button" variant="ghost" onClick={close} disabled={saving}>
          Cancel
        </Button>
      </div>
    </form>
  )
}
