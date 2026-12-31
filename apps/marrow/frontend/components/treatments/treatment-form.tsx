'use client'

import { useState } from 'react'
import { toast } from 'sonner'
import { Button, formatLocalDate } from '@f0rge/ui'
import { NumberInput, Select, Textarea, TextInput, useForm } from '@f0rge/ui/forms'
import { handleMutationError } from '@f0rge/ui/api'
import { useCreateTreatment, useUpdateTreatment, useDeleteTreatment } from '@/lib/api/hooks'
import type { Treatment, TreatmentType } from '@/lib/api/types'

interface TreatmentFormProps {
  courses: Treatment[]
  treatment?: Treatment
  onSave: (course: Treatment) => void
  onDelete: () => void
  onCancel: () => void
}

export const treatmentTypes: { value: TreatmentType; label: string }[] = [
  { value: 'antibiotic', label: 'Antibiotic' },
  { value: 'antimicrobial', label: 'Antimicrobial' },
  { value: 'prescription', label: 'Prescription' },
  { value: 'intervention', label: 'Intervention' },
  { value: 'protocol', label: 'Protocol' },
  { value: 'other', label: 'Other' },
]

export function TreatmentForm({ courses, treatment, onSave, onDelete, onCancel }: TreatmentFormProps) {
  const [confirm, setConfirm] = useState(false)
  const create = useCreateTreatment()
  const update = useUpdateTreatment()
  const remove = useDeleteTreatment()
  const pending = create.isPending || update.isPending || remove.isPending
  const groups = Array.from(new Map(courses.flatMap(t => t.group_name
    ? [[t.group_name.toLowerCase(), t.group_name] as const] : [])).values()).sort()
  const form = useForm({
    initialValues: {
      name: treatment?.name ?? '', type: treatment?.type ?? 'other',
      start: treatment?.start_date ?? formatLocalDate(new Date()), end: treatment?.end_date ?? '',
      dose: treatment?.dose ?? '', doses: treatment?.doses_per_day?.toString() ?? '',
      group: treatment?.group_name ?? '', notes: treatment?.notes ?? '',
    },
    validate: {
      name: value => value.trim() ? null : 'Enter a treatment name.',
      start: value => value ? null : 'Choose a start date.',
      end: (value, values) => value && value < values.start ? 'Choose the start date or later.' : null,
      doses: value => value && !/^(?:[1-9]|1[0-2])$/.test(value) ? 'Enter a whole number from 1 to 12.' : null,
    },
  })

  const save = form.onSubmit(async values => {
    const data = {
      name: values.name.trim(), type: values.type, start_date: values.start, end_date: values.end || null,
      dose: values.dose.trim() || null, doses_per_day: values.doses ? Number(values.doses) : null,
      group_name: values.group.trim() || null, notes: values.notes.trim() || null,
      ...(!values.end && treatment?.end_date ? { end_reason: null, end_note: null } : {}),
    }
    try {
      const result = treatment ? await update.mutateAsync({ id: treatment.id, data }) : await create.mutateAsync(data)
      toast.success(treatment ? 'Treatment updated' : 'Treatment added')
      onSave(result)
    } catch (error) {
      handleMutationError(error, 'Could not save this treatment.')
    }
  }, errors => form.getInputNode(Object.keys(errors)[0])?.focus())

  async function deleteCourse() {
    if (!treatment) return
    try {
      await remove.mutateAsync(treatment.id)
      toast.success('Treatment deleted')
      onDelete()
    } catch (error) {
      handleMutationError(error, 'Could not delete this treatment.')
    }
  }

  return <>
    <h1 tabIndex={-1}>{treatment ? 'Edit treatment' : 'Add treatment'}</h1>
    <form className="rec-form course-form" onSubmit={save} noValidate>
      <TextInput autoFocus label="Treatment name" maxLength={200} {...form.getInputProps('name')} />
      <div className="rec-pair">
        <TextInput label="Start date" type="date" {...form.getInputProps('start')} />
        <TextInput label="End date if finished" type="date" min={form.values.start} {...form.getInputProps('end')} />
      </div>
      <div className="rec-pair">
        <TextInput label="Dose (optional)" maxLength={500} {...form.getInputProps('dose')} />
        <NumberInput label="Doses per day (optional)" hideControls min={1} max={12} allowDecimal={false}
          {...form.getInputProps('doses')} onChange={value => form.setFieldValue('doses', String(value))} />
      </div>
      <div className="rec-pair">
        <Select label="Type" allowDeselect={false} data={treatmentTypes} {...form.getInputProps('type')} />
        <TextInput label="Group (optional)" maxLength={100} list="course-groups" {...form.getInputProps('group')} />
        <datalist id="course-groups">{groups.map(group => <option key={group} value={group} />)}</datalist>
      </div>
      <Textarea label="Notes (optional)" minRows={2} maxRows={8} autosize {...form.getInputProps('notes')} />
      <div className="rec-actions">
        <Button type="submit" className="rec-primary" disabled={pending}>{form.submitting ? 'Saving…' : 'Save treatment'}</Button>
        <Button type="button" className="rec-secondary" variant="outline" onClick={onCancel} disabled={pending}>Cancel</Button>
        {treatment && !confirm && <Button variant="ghost" type="button" disabled={pending} className="rec-delete ml-auto"
          onClick={() => setConfirm(true)}>Delete treatment</Button>}
      </div>
      {confirm && <div role="group" aria-label="Confirm deletion">
        <p>Delete {treatment?.name} and its dose history? This can’t be undone.</p>
        <div className="rec-actions">
          <Button type="button" variant="ghost" className="rec-delete" disabled={pending} onClick={deleteCourse}>Confirm delete</Button>
          <Button type="button" variant="ghost" className="rec-link" disabled={pending} onClick={() => setConfirm(false)}>Keep treatment</Button>
        </div>
      </div>}
    </form>
  </>
}
