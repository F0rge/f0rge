import { Button } from '@f0rge/ui'
import { ChevronRight } from 'lucide-react'
import type { Comparison, Factor, Observation, Outcome } from '@/lib/signals/patterns'
import { shortDay } from '@/lib/signals/calendar'
import { navigate } from '@/lib/signals/query'

interface BaseProps {
  outcome: Outcome
  factor: Factor
  openDay: (day: string) => void
}

interface EvidenceProps extends BaseProps {
  c: Comparison
  exceptions: Observation[]
  filter: string | null
  show: (mode: string) => void
  expanded: boolean
}

const why = {
  outcome: 'Outcome missing',
  earlier: 'Earlier record missing',
  priorFlare: 'Previous flare status unknown',
  continuation: 'Previous day was a flare',
}
export function PatternEvidence({
  c,
  filter,
  show,
  expanded,
  openDay,
  outcome: o,
  factor: f,
  exceptions,
}: EvidenceProps) {
  const choices = [
    {
      key: 'all',
      items: c.rows,
      text: c.rows.length === 1 ? '1 day' : 'All ' + c.rows.length + ' days',
      heading: 'Compared dates',
    },
    {
      key: 'other',
      items: exceptions,
      text: exceptions.length + (exceptions.length === 1 ? ' exception' : ' exceptions'),
      heading: 'Days that went the other way',
    },
    { key: 'gaps', items: c.gaps, text: c.gaps.length + ' excluded', heading: 'Excluded dates' },
  ]
  const selected =
    choices.find((v) => v.key === filter) ??
    (filter === 'yes'
      ? { items: c.yes.items, heading: f.yes }
      : filter === 'no'
        ? { items: c.no.items, heading: f.no }
        : null)
  return (
    <>
      <div className="evidence-links">
        {choices
          .filter((v) => v.items.length)
          .map((choice) => (
            <Button
              key={choice.key}
              variant="ghost"
              className="soft-link"
              aria-expanded={filter === choice.key}
              onClick={() => show(choice.key)}
            >
              {choice.text}
            </Button>
          ))}
      </div>
      {selected && selected.items.length > 0 && (
        <div className="evidence-list">
          <h3>{selected.heading}</h3>
          {filter !== 'gaps' && (
            <div className="proof-head">
              <span>Day</span>
              <span>{f.name}</span>
              <span>{o.name}</span>
            </div>
          )}
          {[...selected.items]
            .reverse()
            .slice(0, expanded ? undefined : 7)
            .map((row) => (
              <Button
                key={row.day}
                className={'action-row ' + ('why' in row ? 'gap-row' : 'proof-row')}
                variant="ghost"
                onClick={() => openDay(row.day)}
              >
                <span>{shortDay(row.day)}</span>
                {'why' in row ? (
                  <span>{why[row.why]}</span>
                ) : (
                  <>
                    <span>{row.exposed ? f.yes : f.no}</span>
                    <strong>{row.hit ? 'Yes' : 'No'}</strong>
                  </>
                )}
                <ChevronRight size={15} />
              </Button>
            ))}
          {selected.items.length > 7 && (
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
    </>
  )
}
