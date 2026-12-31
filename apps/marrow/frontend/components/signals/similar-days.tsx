import { Button } from '@f0rge/ui'
import { ChevronRight } from 'lucide-react'
import type { matchDays } from '@/lib/signals/matching'
import type { Factor, Outcome } from '@/lib/signals/patterns'
import { shortDay } from '@/lib/signals/calendar'

interface BaseProps {
  outcome: Outcome
  factor: Factor
  openDay: (day: string) => void
}

interface MatchProps extends BaseProps {
  matched: ReturnType<typeof matchDays>
}
export function SimilarDays({ matched, openDay, outcome: o, factor: f }: MatchProps) {
  const total = matched.pairs.length
  return (
    <details className="pattern-rules matched-check">
      <summary>
        Compare similar days{' '}
        {total > 0 && (
          <span>
            ({total} {total === 1 ? 'pair' : 'pairs'})
          </span>
        )}
      </summary>
      <p>
        Weekdays are matched with weekdays and weekends with weekends, no more than two weeks apart. Each pair had
        similar wellbeing{f.id !== 'priorStress' ? ' and stress' : ''} the day before.{' '}
        {o.id === 'onset' ? 'Each followed a flare-free day.' : 'Both previous days had the same outcome status.'}{' '}
        Each date is used once.
      </p>
      {total ? (
        <>
          <p>
            <strong>
              {o.name} occurred on {matched.yes} of {total} days
            </strong>{' '}
            in the first group and{' '}
            <strong>
              {matched.no} of {total}
            </strong>{' '}
            in the second.{' '}
            {matched.tied === total
              ? 'All pairs had the same outcome.'
              : matched.tied === 1
                ? 'One pair had the same outcome.'
                : matched.tied + ' pairs had the same outcome.'}{' '}
            Other differences can remain.
          </p>
          <div className="match-row">
            <b>{f.yes}</b>
            <b>{f.no}</b>
          </div>
          {matched.pairs.map(({ a, b }) => (
            <div key={a.day} className="match-row">
              {[a, b].map((row) => (
                <Button key={row.day} className="soft-link" variant="ghost" onClick={() => openDay(row.day)}>
                  {shortDay(row.day)} {row.hit ? 'Yes' : 'No'}
                  <ChevronRight size={14} />
                </Button>
              ))}
            </div>
          ))}
        </>
      ) : (
        <p>No comparable pairs yet. The raw counts above still include every answered day.</p>
      )}
    </details>
  )
}
