import { Button, formatDisplayDate } from '@f0rge/ui'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import type { Treatment } from '@/lib/api/types'
import { groupTreatments } from './group-treatments'
import { shiftDate, timelineRange, timelineBar } from './timeline'

interface TimelineProps {
  treatments: Treatment[]
  today: string
  start: string | null
  expanded: boolean
  setStart: (value: string | null) => void
  expand: () => void
  onTreatmentClick: (t: Treatment) => void
}

export function TreatmentTimeline({ treatments, today, start, expanded, setStart, expand, onTreatmentClick }: TimelineProps) {
  const { first, last, zoom } = timelineRange(treatments, today, start)
  const visible = treatments.filter(t => timelineBar(t, first, last, today))
  const dateLabels = <><span>{formatDisplayDate(first)}</span><span>{formatDisplayDate(last)}</span></>
  return (
    <div className="course-timeline">
      <div className="course-axis">
        <Button className="rec-link" variant="ghost" aria-pressed={zoom}
          onClick={() => setStart(zoom ? null : shiftDate(today, -89))}>{zoom ? 'Show all dates' : 'Last 90 days'}</Button>
        <div>
          {zoom && <Button variant="ghost" aria-label="Previous 30 days" onClick={() => setStart(shiftDate(first, -30))}>
            <ChevronLeft size={16} />
          </Button>}
          {dateLabels}
          {zoom && <Button variant="ghost" aria-label="Next 30 days" onClick={() => setStart(shiftDate(first, 30))}>
            <ChevronRight size={16} />
          </Button>}
        </div>
      </div>
      {!visible.length && <p role="status">No treatments in this date range.</p>}
      {groupTreatments(visible.slice(0, expanded ? undefined : 5)).map((group, i) => <div key={i}>
        {group.label && <h3 className="course-group">{group.label}</h3>}
        {group.treatments.map(t => {
          const bar = timelineBar(t, first, last, today)
          if (!bar) return null
          return (
            <Button className="course-lane" key={t.id} variant="ghost" onClick={() => onTreatmentClick(t)}>
              <span>{t.name}<small>{formatDisplayDate(t.start_date)}
                {t.end_date ? ' to ' + formatDisplayDate(t.end_date) : t.start_date <= today ? ' to today' : ' (planned)'}</small></span>
              <span className="course-track" aria-hidden>
                <span style={{ left: 'min(calc(100% - 3px), ' + bar.left + '%)', width: bar.width + '%' }} />
              </span>
              <ChevronRight size={17} />
            </Button>
          )
        })}
      </div>)}
      {!expanded && visible.length > 5 && <Button variant="outline" className="rec-secondary" onClick={expand}>Show more</Button>}
    </div>
  )
}
