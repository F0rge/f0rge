'use client'

import { useState } from 'react'
import { Button, formatDisplayDate } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { ChevronDown, ChevronRight, Paperclip } from 'lucide-react'
import { toast } from 'sonner'
import type { Lab } from '@/lib/api/types'
import { useDeleteLab } from '@/lib/api/hooks'
import { LabAttachment } from './lab-attachment'
import { LabReading } from './lab-reading'
import { reference, type Observation } from './lab-data'
import { Spark } from './lab-chart'

interface Props {
  report: Lab
  history: Map<string, Observation[]>
  open: (key: string) => void
  edit: () => void
  onDelete: () => void
}

export function AttachedReport({ report }: { report: Lab }) {
  const [open, setOpen] = useState(false)
  if (!report.attachment_path) return null
  return <details className="lab-attached" onToggle={e => setOpen(e.currentTarget.open)}>
    <summary><Paperclip size={16} />Attached file <ChevronDown size={16} /></summary>
    {open && <LabAttachment lab={report} pdfPreview />}
  </details>
}

export function ReportDetail({ report, history, open, edit, onDelete }: Props) {
  const [deleting, confirm] = useState(false)
  const [all, more] = useState(false)
  const remove = useDeleteLab()
  const review = report.review_status === 'needs_review'
  const { extraction_confidence: confidence, extraction_model: model } = report

  async function deleteReport() {
    try {
      await remove.mutateAsync(report.id)
      toast.success('Report deleted')
      onDelete()
    } catch (error) {
      handleMutationError(error, 'Could not delete the report.')
    }
  }

  return <>
    <div className="lab-detail-title">
      <h2 tabIndex={-1}>{report.name}</h2>
      <Button className="rec-secondary" variant="ghost" onClick={edit}>{review ? 'Review' : 'Edit report'}</Button>
    </div>
    <div className="lab-summary">
      <span>{formatDisplayDate(report.lab_date)}</span>
      <span className="capitalize">{report.type}</span>
      {report.lab_location && <span>{report.lab_location}</span>}
    </div>
    {review && <p className="lab-warn">Check this report against the original before using its results.</p>}
    {report.notes && <p className="lab-notes">{report.notes}</p>}
    <AttachedReport report={report} />
    {report.markers.length ? <div className="lab-results">
      <div className="lab-table-head"><span>Marker</span><span>Result</span><span>Reference</span><span>Trend</span></div>
      {report.markers.slice(0, all ? undefined : 7).map(m => {
        const points = history.get(String(m.catalog_id))?.filter(item => item.date <= report.lab_date) ?? []
        return <Button className="rec-result lab-line" key={m.id} variant="ghost" onClick={() => open(String(m.catalog_id))}>
          <span>{m.display_name}</span>
          <LabReading reading={m} />
          <span className="lab-ref"><span>Reference </span>{reference(m) || '—'}</span>
          <span className="lab-mini">{!review && m.value != null && <Spark points={points} unit={m.unit ?? ''} />}</span>
          <ChevronRight size={15} />
        </Button>
      })}
      {!all && report.markers.length > 7 && <Button className="rec-link" variant="ghost"
        onClick={() => more(true)}>Show more markers</Button>}
    </div> : <p className="rec-status">No markers recorded.</p>}
    {model && <p className="rec-status mt-4">Extracted by {model}
      {confidence != null && ' · ' + Math.round(confidence * 100) + '% confidence'}</p>}
    <div className="lab-delete">
      {deleting ? <div role="group" aria-label="Confirm deletion">
        <p>Delete {report.name} and its {report.attachment_path ? 'file and ' : ''}results? This can’t be undone.</p>
        <div className="rec-actions">
          <Button variant="ghost" className="rec-delete" onClick={deleteReport} disabled={remove.isPending}>
            {remove.isPending ? 'Deleting…' : 'Confirm delete'}
          </Button>
          <Button className="rec-secondary" variant="ghost" disabled={remove.isPending}
            onClick={() => confirm(false)}>Cancel</Button>
        </div>
      </div> : <Button variant="ghost" className="rec-delete" onClick={() => confirm(true)}>Delete report</Button>}
    </div>
  </>
}
