import { useState } from 'react'
import { Button, formatDisplayDate } from '@f0rge/ui'
import type { Treatment } from '@/lib/api/types'
import { DiscontinueDialog } from './discontinue-dialog'
import { getEndReasonLabel } from './end-reason'
import { daysBetween } from './timeline'
import { treatmentTypes } from './treatment-form'

interface Props {
  treatment: Treatment
  today: string
  onEdit: () => void
  onEnded: (course: Treatment) => void
}

export function TreatmentDetail({ treatment: t, today, onEdit, onEnded }: Props) {
  const [showReason, setShowReason] = useState(false)
  const upcoming = t.start_date > today
  const ended = !!t.end_date && t.end_date <= today
  return (
    <div className="course-detail">
      <h2 tabIndex={-1}><span>{t.name}</span><span>Treatment details</span></h2>
      <dl>
        <dt>Type</dt><dd>{treatmentTypes.find(item => item.value === t.type)?.label ?? t.type}</dd>
        {t.group_name && <><dt>Group</dt><dd>{t.group_name}</dd></>}
        <dt>{upcoming ? 'Starts' : 'Started'}</dt><dd>{formatDisplayDate(t.start_date)}</dd>
        {t.end_date && <><dt>{ended ? 'Ended' : 'Ends'}</dt><dd>{formatDisplayDate(t.end_date)}</dd></>}
        {!upcoming && !ended && <><dt>Progress</dt><dd>Day {daysBetween(t.start_date, today) + 1}</dd></>}
        {t.dose && <><dt>Dose</dt><dd>{t.dose}</dd></>}
        {t.doses_per_day != null && <><dt>Doses per day</dt><dd>{t.doses_per_day}</dd></>}
        {t.end_reason && <><dt>Reason</dt><dd>{getEndReasonLabel(t.end_reason)}</dd></>}
        {t.end_note && <><dt>Explanation</dt><dd>{t.end_note}</dd></>}
      </dl>
      {t.notes && <p>{t.notes}</p>}
      <div className="rec-actions">
        <Button className="rec-secondary" variant="outline" onClick={onEdit}>Edit treatment</Button>
        {!upcoming && <Button variant="ghost" className="rec-link" onClick={() => setShowReason(true)}>
          {ended ? 'Update reason' : 'Discontinue'}
        </Button>}
      </div>
      {showReason && <DiscontinueDialog open onOpenChange={setShowReason}
        treatment={t} onSaved={onEnded} />}
    </div>
  )
}
