'use client'

import { toast } from 'sonner'
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from '@f0rge/ui'
import { Button } from '@f0rge/ui'
import { Select, Textarea, useForm } from '@f0rge/ui/forms'
import { useUpdateTreatment } from '@/lib/api/hooks'
import { handleMutationError } from '@f0rge/ui/api'
import type { Treatment } from '@/lib/api/types'
import { formatLocalDate } from '@f0rge/ui'
import { END_REASON_OPTIONS } from './end-reason'

interface DiscontinueDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  onSaved: (course: Treatment) => void
  treatment: Treatment
}

export function DiscontinueDialog({ open, onOpenChange, treatment, onSaved }: DiscontinueDialogProps) {
  const today = formatLocalDate(new Date())
  const isCorrection = !!treatment.end_date && treatment.end_date <= today
  const updateMutation = useUpdateTreatment()

  const form = useForm({
    mode: 'uncontrolled',
    initialValues: {
      reason: treatment.end_reason ?? '',
      note: treatment.end_note ?? '',
    },
    validate: {
      reason: (value) => (value ? null : 'Select a reason'),
    },
  })

  const handleConfirm = form.onSubmit(async (values) => {
    try {
      const result = await updateMutation.mutateAsync({
        id: treatment.id,
        data: {
          end_date: isCorrection ? treatment.end_date : today,
          end_reason: values.reason,
          end_note: values.note.trim() || null,
        },
      })
      toast.success(isCorrection ? 'Reason updated' : 'Treatment discontinued')
      onOpenChange(false)
      onSaved(result)
    } catch (err) {
      handleMutationError(err, 'Failed to discontinue treatment')
    }
  })

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{isCorrection ? 'Update reason' : 'Discontinue treatment'}</DialogTitle>
          <DialogDescription>
            {isCorrection
              ? `Update why ${treatment.name} was stopped.`
              : `Record why ${treatment.name} is being stopped.`}
          </DialogDescription>
        </DialogHeader>

        <form onSubmit={handleConfirm} className="space-y-4">
          <Select
            comboboxProps={{ withinPortal: false }}
            key={form.key('reason')}
            label="Reason"
            placeholder="Select a reason"
            data={END_REASON_OPTIONS.map((o) => ({ value: o.value, label: o.label }))}
            {...form.getInputProps('reason')}
          />

          <Textarea
            key={form.key('note')}
            label="Explanation (optional)"
            placeholder="Optional details..."
            maxLength={1000}
            minRows={3}
            {...form.getInputProps('note')}
          />

          <DialogFooter>
            <Button className="min-h-11 rounded-full px-5" type="submit" disabled={updateMutation.isPending}>
              {updateMutation.isPending ? 'Saving...' : isCorrection ? 'Save reason' : 'Discontinue'}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
