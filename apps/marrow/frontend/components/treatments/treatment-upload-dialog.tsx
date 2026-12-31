'use client'

import { useState } from 'react'
import { handleMutationError } from '@f0rge/ui/api'
import { Button, Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@f0rge/ui'
import { useExtractTreatmentUpload } from '@/lib/api/hooks'
import { DocumentPicker } from '@/components/records/document-picker'
import { TreatmentReviewDialog } from './treatment-review-dialog'

interface TreatmentUploadDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
}

export function TreatmentUploadDialog({ open, onOpenChange }: TreatmentUploadDialogProps) {
  const [file, setFile] = useState<File>()
  const extract = useExtractTreatmentUpload()
  const result = extract.data
  if (result) {
    return <TreatmentReviewDialog open={open} onOpenChange={onOpenChange}
      candidates={result.payload.treatments}
      extractionMeta={{ model: result.model, confidence: result.payload.confidence, attempts: result.attempts }} />
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Upload prescription</DialogTitle>
          <DialogDescription>Review the treatments found by your configured AI service before saving them.</DialogDescription>
        </DialogHeader>
        <DocumentPicker file={file} onChoose={setFile} disabled={extract.isPending} />
        {file && <Button className="min-h-11 rounded-full" disabled={extract.isPending} onClick={() => extract.mutate(file, {
          onError: error => handleMutationError(error, 'Could not extract treatments.'),
        })}>{extract.isPending ? 'Reading prescription…' : 'Extract treatments'}</Button>}
      </DialogContent>
    </Dialog>
  )
}
