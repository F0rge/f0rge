import { Button } from '@f0rge/ui'
import { ChevronRight } from 'lucide-react'
import { stamp } from '@/lib/signals/calendar'
import { labels, labelFor, type Journal } from '@/lib/signals/measurements'
import { navigate, type Route } from '@/lib/signals/query'

export interface TrendsProps {
  days: string[]
  entries: Journal
  route: Route
}
interface RatingsProps extends TrendsProps {
  selected: string
  pick: (day: string) => void
}
export function Ratings({ days, entries, selected, pick, route }: RatingsProps) {
  const { metric, compare, params } = route
  const detail = params.get('detail') === 'ratings'
  const expanded = params.get('list') === 'all'
  return (
    <section className="signal-list">
      <Button
        className="action-row"
        variant="ghost"
        aria-expanded={detail}
        onClick={() => navigate({ detail: detail ? null : 'ratings', list: null }, true)}
      >
        {detail ? 'Hide daily ratings' : 'Show daily ratings'}
        <ChevronRight size={16} />
      </Button>
      {detail && (
        <div>
          <div className="read-columns">
            <span>Date</span>
            <span>{labels[metric]}</span>
            {compare && <span>{labels[compare]}</span>}
          </div>
          {[...days]
            .reverse()
            .slice(0, expanded ? days.length : 7)
            .map((day) => (
              <Button
                key={day}
                className="action-row read-columns"
                variant="ghost"
                onClick={() => {
                  pick(day)
                  document.getElementById('reading')?.scrollIntoView({ block: 'nearest' })
                }}
                aria-pressed={day === selected}
              >
                <span>{stamp(day)}</span>
                <span>{labelFor(entries[day], metric)}</span>
                {compare && <span>{labelFor(entries[day], compare)}</span>}
                <ChevronRight size={16} />
              </Button>
            ))}
          {days.length > 7 && (
            <Button
              className="soft-link"
              variant="ghost"
              onClick={() => navigate({ list: expanded ? null : 'all' }, true)}
            >
              {expanded ? 'Show fewer' : 'Show more'}
            </Button>
          )}
        </div>
      )}
    </section>
  )
}
