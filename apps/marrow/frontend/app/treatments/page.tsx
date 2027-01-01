'use client'

import { Suspense, useState } from 'react'
import { ChevronRight, Upload } from 'lucide-react'
import { Button, FetchError, formatDisplayDate, formatLocalDate } from '@f0rge/ui'
import { useTreatments } from '@/lib/api/hooks'
import type { Treatment } from '@/lib/api/types'
import { PageShell } from '@/components/layout/page-shell'
import { RecordHeader, RecordLayout } from '@/components/records/record-layout'
import { RecordSkeleton } from '@/components/records/record-loading'
import { useRecordRoute } from '@/components/records/use-record-route'
import { groupTreatments } from '@/components/treatments/group-treatments'
import { treatmentView } from '@/components/treatments/timeline'
import { TreatmentForm } from '@/components/treatments/treatment-form'
import { TreatmentDetail } from '@/components/treatments/treatment-detail'
import { TreatmentUploadDialog } from '@/components/treatments/treatment-upload-dialog'
import { TreatmentTimeline } from '@/components/treatments/treatment-timeline'
import Loading from './loading'
import '@/components/treatments/treatments.css'

const views = [['timeline', 'Timeline'], ['current', 'Ongoing'], ['past', 'Past']] as const

function Treatments() {
  const { data: courses = [], isLoading, isError, refetch } = useTreatments()
  const [upload, showUpload] = useState(false)
  const { id, view, form, expanded, fromTimeline, start, navigate } = useRecordRoute()
  const today = formatLocalDate(new Date())
  const selected = views.find(([key]) => key === view)?.[0] ?? 'timeline'
  const rows = courses.filter(t => treatmentView(t, today) === selected)
  const chosen = rows.find(t => String(t.id) === id)
  const active = chosen ?? rows[0]
  const showAll = expanded || (!!chosen && rows.indexOf(chosen) >= 5)

  function select(next: string, course?: Treatment, replace = false) {
    const remember = course && (selected === 'timeline' || (fromTimeline && replace))
    navigate({
      recView: next, recId: course ? String(course.id) : null, recForm: null,
      recFrom: remember ? 'timeline' : null,
      recMore: expanded && (next === selected || remember || fromTimeline) ? 'yes' : null,
    }, replace)
  }

  function saved(t: Treatment) {
    select(treatmentView(t, today), t, true)
  }

  if (form === 'treatments' || (form === 'edit' && chosen)) {
    return <TreatmentForm courses={courses} treatment={form === 'edit' ? chosen : undefined}
      onCancel={() => navigate({ recForm: null }, true)}
      onSave={saved} onDelete={() => select(selected, undefined, true)} />
  }

  const showMore = () => navigate({ recMore: 'yes' })
  return <>
    <RecordHeader title="Treatments" views={views} selected={selected} onChange={next => select(next)}>
      <Button variant="ghost" className="rec-link" onClick={() => showUpload(true)}><Upload size={16} />Upload</Button>
      <Button className="rec-primary" onClick={() => navigate({ recForm: 'treatments' })}>Add treatment</Button>
    </RecordHeader>
    {isError ? <FetchError message="Failed to load treatments." onRetry={() => refetch()} />
      : isLoading ? <RecordSkeleton />
        : !courses.length ? <p className="rec-status" role="status">No treatments yet. Add a course or upload a prescription.</p>
          : selected === 'timeline' ? (
            <TreatmentTimeline treatments={courses} today={today} start={start} setStart={recStart => navigate({ recStart, recMore: null })}
              expanded={expanded} expand={showMore} onTreatmentClick={t => select(treatmentView(t, today), t)} />
          ) : !active ? <p className="rec-status" role="status">No {selected === 'past' ? 'past' : 'ongoing'} treatments.</p>
            : <RecordLayout open={!!chosen}
              backLabel={fromTimeline ? 'Back to timeline' : 'Back to treatments'}
              back={() => select(fromTimeline ? 'timeline' : selected)}
              index={<>
                {id && !chosen && <p className="rec-status" role="status">That treatment is no longer available here.</p>}
                {groupTreatments(rows.slice(0, showAll ? undefined : 5)).map((group, i) => <div key={i}>
                  {group.label && <h3 className="course-group">{group.label}</h3>}
                  {group.treatments.map(t => <Button className="rec-row" key={t.id} variant="ghost"
                    aria-current={t.id === active.id || undefined} onClick={() => select(selected, t)}>
                    <span>{t.name}<small>{t.start_date > today ? 'Starts ' + formatDisplayDate(t.start_date) :
                      t.end_date ? (t.end_date > today ? 'Ends ' : 'Ended ') + formatDisplayDate(t.end_date)
                        : 'Since ' + formatDisplayDate(t.start_date)}</small></span><ChevronRight size={17} />
                  </Button>)}
                </div>)}
                {!showAll && rows.length > 5 && <Button className="rec-secondary" variant="outline" onClick={showMore}>Show more</Button>}
              </>}>
              <TreatmentDetail key={active.id} today={today} treatment={active} onEnded={saved}
                onEdit={() => navigate({ recForm: 'edit', recId: String(active.id) })} />
            </RecordLayout>}
    {upload && <TreatmentUploadDialog open onOpenChange={showUpload} />}
  </>
}

export default function TreatmentsPage() {
  return <Suspense fallback={<Loading />}>
    <PageShell className="rec-page course-page"><Treatments /></PageShell>
  </Suspense>
}
