'use client'

import { useRef, useState } from 'react'
import { ArrowLeft, ChevronDown, Plus } from 'lucide-react'
import { toast } from 'sonner'
import { Button, formatLocalDate } from '@f0rge/ui'
import { Select, Textarea, TextInput, useForm } from '@f0rge/ui/forms'
import { handleMutationError } from '@f0rge/ui/api'
import { useCreateLab, useUpdateLab } from '@/lib/api/hooks'
import type { ExtractionResult, Lab, LabType } from '@/lib/api/types'
import { AttachedReport } from './lab-report'
import { Measure } from './lab-measure'
import type { Marker } from './lab-data'
import { markerDraft, markerPayload, markerIssues, type Issues, type MarkerDraft } from './marker-data'

const types: LabType[] = ['blood', 'breath', 'imaging', 'microbiology', 'allergy', 'comprehensive', 'other']
const options = types.map(value => ({ value, label: value[0].toUpperCase() + value.slice(1) }))

interface Props {
  existing?: Lab
  preset?: Marker
  extracted?: ExtractionResult
  onSave: (report: Lab) => void
  cancel: () => void
}

function focusNext(selector: string) {
  requestAnimationFrame(() => document.querySelector<HTMLElement>('.lab-editor ' + selector)?.focus())
}

export function LabForm({ existing, preset, extracted, onSave, cancel }: Props) {
  const create = useCreateLab()
  const update = useUpdateLab()
  const today = formatLocalDate(new Date())
  const pending = create.isPending || update.isPending
  const source = existing ?? extracted?.payload.lab
  const review = existing?.review_status === 'needs_review'
  const form = useForm({
    initialValues: {
      name: source?.name || 'Lab results', date: source?.lab_date ?? today,
      type: source?.type ?? 'blood', location: source?.lab_location ?? '', notes: source?.notes ?? '',
    },
    validate: {
      name: value => value.trim() ? null : 'Enter a report name.',
      date: value => !value ? 'Enter the test date.' : value > today ? 'Choose today or an earlier date.' : null,
    },
  })
  const [rows, setRows] = useState<MarkerDraft[]>(() => {
    const markers = existing?.markers ?? extracted?.payload.markers
    return markers ? markers.map((m, i) => markerDraft(i, m)) : [markerDraft(0, undefined, preset)]
  })
  const serial = useRef(rows.length)
  const [issues, warn] = useState<Record<number, Issues>>({})
  const [meta, setMeta] = useState(!!(source?.notes || source?.lab_location))
  const [problem, setProblem] = useState('')

  function change(key: number, patch: Partial<MarkerDraft>) {
    warn({ ...issues, [key]: {} })
    setProblem('')
    setRows(rows.map(row => row.key === key ? { ...row, ...patch } : row))
  }

  function add() {
    const key = serial.current++
    setRows([...rows, markerDraft(key)])
    setProblem('')
    focusNext('[data-field="' + key + '"] input')
  }

  function remove(key: number) {
    const rest = rows.filter(row => row.key !== key)
    setRows(rest)
    setProblem('')
    focusNext(rest.length ? '.lab-measure input' : '.lab-add-marker')
  }

  async function save(later: boolean) {
    if (pending) return
    const failed: Record<number, Issues> = {}
    for (const row of rows) {
      const rowIssues = markerIssues(row)
      if (Object.keys(rowIssues).length) failed[row.key] = rowIssues
    }
    warn(failed)
    if (form.validate().hasErrors || Object.keys(failed).length) {
      focusNext('input[data-error=true]')
      return
    }
    const { name, date, type, notes, location } = form.values
    if (!rows.length && !notes.trim() && !existing?.attachment_path) {
      setProblem('Add a marker or include notes about the test.')
      focusNext('.lab-add-marker')
      return
    }
    const data = {
      name: name.trim(), lab_date: date, type, lab_location: location.trim() || null,
      notes: notes.trim() || null, markers: rows.map(markerPayload),
    }
    try {
      const result = existing ? await update.mutateAsync({
        id: existing.id, data: { ...data, review_status: later ? 'needs_review' : 'confirmed' },
      }) : await create.mutateAsync(data)
      toast.success(later ? 'Saved for review' : existing ? 'Report updated' : 'Result saved')
      onSave(result)
    } catch (error) {
      handleMutationError(error, 'Could not save your report.')
    }
  }

  const title = existing ? (review ? 'Review report' : 'Edit report') : extracted ? 'Review results' : 'Record result'
  return <div className="lab-editor">
    <Button className="rec-link" variant="ghost" onClick={cancel} disabled={pending}><ArrowLeft size={16} />Back to Labs</Button>
    <h1 tabIndex={-1}>{title}</h1>
    {extracted && <div role="status" className="lab-imported">
      <p>{rows.length} {rows.length === 1 ? 'marker' : 'markers'} found. Check the date, values and units against the original before saving.</p>
      <p>{extracted.model} · {Math.round(extracted.payload.confidence * 100)}% confidence · {extracted.attempts} {extracted.attempts === 1 ? 'attempt' : 'attempts'}</p>
    </div>}
    <form className="rec-form lab-form" onSubmit={event => { event.preventDefault(); void save(false) }} noValidate>
      <fieldset disabled={pending} className="lab-metadata">
        <h2>Report</h2>
        <TextInput label="Report name" maxLength={200} {...form.getInputProps('name')} />
        <div className="lab-date-type">
          <TextInput label="Test date" type="date" max={today} {...form.getInputProps('date')} />
          <Select label="Type" allowDeselect={false} data={options} {...form.getInputProps('type')} />
        </div>
        <Button type="button" className="lab-options-toggle rec-link" variant="ghost" aria-expanded={meta} onClick={() => setMeta(!meta)}>
          Location and notes<ChevronDown size={16} />
        </Button>
        <div className="lab-optional-fields">
          <TextInput label="Location (optional)" maxLength={200} {...form.getInputProps('location')} />
          <Textarea label="Notes (optional)" autosize minRows={2} maxRows={8} {...form.getInputProps('notes')} />
        </div>
        {existing && <AttachedReport report={existing} />}
      </fieldset>
      <fieldset disabled={pending} className="lab-fields">
        <h2>Results</h2>
        {rows.map((row, i) => <Measure key={row.key} draft={row} index={i} issues={issues[row.key]}
          change={patch => change(row.key, patch)} remove={() => remove(row.key)} />)}
        <Button type="button" className="lab-add-marker rec-link" variant="ghost" onClick={add}>
          <Plus size={16} />Add marker
        </Button>
        {problem && <p className="lab-warn" role="alert">{problem}</p>}
        <div className="rec-actions">
          <Button type="submit" className="rec-primary">{pending ? 'Saving…' : review ? 'Confirm results' :
            existing ? 'Save changes' : 'Save result'}</Button>
          {review && <Button type="button" variant="ghost" className="rec-secondary" onClick={() => save(true)}>
            Save for review
          </Button>}
          <Button type="button" className="rec-link" variant="ghost" onClick={cancel}>Cancel</Button>
        </div>
      </fieldset>
    </form>
  </div>
}
