'use client'

import { useState } from 'react'
import { ArrowLeft } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { Textarea } from '@f0rge/ui/forms'
import { handleMutationError } from '@f0rge/ui/api'
import { useExtractLabText, useExtractLabUpload, useImportLabUpload } from '@/lib/api/hooks'
import type { ExtractionResult, Lab } from '@/lib/api/types'
import { DocumentPicker } from '@/components/records/document-picker'

interface Props {
  cancel: () => void
  review: (results: ExtractionResult) => void
  saved: (lab: Lab) => void
}

export function LabUpload({ cancel, review, saved }: Props) {
  const [file, choose] = useState<File>()
  const [paste, setPaste] = useState(false)
  const [text, setText] = useState('')
  const extractText = useExtractLabText()
  const extractUpload = useExtractLabUpload()
  const importUpload = useImportLabUpload()
  const pending = extractText.isPending || extractUpload.isPending || importUpload.isPending

  async function read(keep: boolean) {
    if (pending) return
    try {
      if (paste) review(await extractText.mutateAsync(text.trim()))
      else if (file && keep) saved(await importUpload.mutateAsync({ file }))
      else if (file) review(await extractUpload.mutateAsync(file))
    } catch (error) {
      handleMutationError(error, 'Could not read the report. Try another file or enter results manually.')
    }
  }

  return <div className="lab-import">
    <Button variant="ghost" className="rec-link" disabled={pending} onClick={cancel}><ArrowLeft size={16} />Back to Labs</Button>
    <h1 tabIndex={-1}>Upload a report</h1>
    <div className="lab-switch" role="group" aria-label="Report source">
      <Button variant="ghost" disabled={pending} aria-pressed={!paste} onClick={() => setPaste(false)}>File</Button>
      <Button variant="ghost" disabled={pending} aria-pressed={paste} onClick={() => setPaste(true)}>Paste text</Button>
    </div>
    {paste ? <div className="rec-form">
      <Textarea label="Report text" minRows={6} maxRows={16} autosize value={text}
        disabled={pending} onChange={event => setText(event.currentTarget.value)} />
    </div> : <DocumentPicker file={file} onChoose={choose} disabled={pending} />}
    <p>AI reads your report when you continue. Review the extracted results before saving.
      {!paste && ' This saves results only. Import with original saves the file and results immediately.'}</p>
    <div className="rec-actions">
      <Button className="rec-primary" disabled={pending || (paste ? !text.trim() : !file)} onClick={() => read(false)}>
        {extractUpload.isPending || extractText.isPending ? 'Reading…' : 'Review results'}
      </Button>
      {!paste && <Button variant="ghost" className="rec-secondary" disabled={pending || !file} onClick={() => read(true)}>
        {importUpload.isPending ? 'Importing…' : 'Import with original'}
      </Button>}
    </div>
  </div>
}
