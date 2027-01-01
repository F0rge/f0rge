import { useState } from 'react'
import { Button } from '@f0rge/ui'
import { ChevronDown } from 'lucide-react'
import { shortDay } from '@/lib/signals/calendar'
import type { checks } from '@/lib/signals/predictions'
import type { Factor, Outcome, Comparison } from '@/lib/signals/patterns'
import { ReviewLink } from './review-link'

function metricFor(o: Outcome) {
  if (o.id === 'onset') return 'flare'
  if (o.id === 'good' || o.id === 'bad') return 'overall'
  if (o.id === 'bloat') return 'bloating'
  if (o.id === 'rest') return 'sleep'
  return o.id
}

function factorKey(f: Factor) {
  return f.id === 'priorStress' ? 'stress' : f.id
}

type ReadoutProps = {
  openDay: (day: string) => void
  outcome: Outcome
  factor: Factor
  comparison: Comparison
  tests: ReturnType<typeof checks>
}
export function ModelReadout({ openDay, outcome: o, factor: f, comparison: c, tests: v }: ReadoutProps) {
  const [detail, expand] = useState(false)
  const exception = v.exceptions.at(-1)
  const next = c.gaps
    .slice()
    .reverse()
    .find((g) => g.why !== 'continuation')
  const method = !v.valid
    ? 'Too early to tell'
    : !c.robust
      ? 'Sensitive to one day'
      : v.better
        ? 'Lower error across weeks'
        : v.candidate
          ? 'One week mattered too much'
          : 'No clear prediction gain'
  const imported = next?.why === 'earlier' && !f.section
  const missingName =
    o.id === 'flare' || o.id === 'onset'
      ? 'flare answer'
      : o.id === 'good' || o.id === 'bad'
        ? 'wellbeing rating'
        : o.id === 'bloat'
          ? 'bloating rating'
          : o.id === 'rest'
            ? 'sleep rating'
            : o.id === 'stress'
              ? 'stress rating'
              : o.name.toLowerCase() + ' entry'
  return (
    <aside className="pattern-aside">
      <div className="model-readout">
        <p>
          Did {f.name.toLowerCase()} help predict {o.name.toLowerCase()}?
        </p>
        <h3>{method}</h3>
        <p>
          {!c.rows.length
            ? 'A prediction needs days with different answers. Start with a single check-in to see the counts.'
            : !v.valid
              ? 'You can compare the counts now. There aren’t enough varied days to judge prediction yet.'
              : !c.robust
                ? 'The comparison changes too easily to rely on.'
                : 'We tested ' +
                  v.predictions.length +
                  ' later days using only earlier entries for training. ' +
                  (v.better
                    ? 'The improvement held when we left out each test week in turn. This still can’t tell us the cause.'
                    : v.candidate
                      ? 'The apparent gain did not repeat consistently across weeks.'
                      : 'The history-only model worked about as well or better.')}
        </p>
        <Button className="soft-link" variant="ghost" aria-expanded={detail} onClick={() => expand(!detail)}>
          How it was tested
          <ChevronDown size={15} />
        </Button>
        {detail && (
          <div className="method-details">
            <p>
              For each later day, two models use the same past dates, time trend, weekend status and previous
              outcome. Only one includes {f.name.toLowerCase()}.
            </p>
            {v.baseline !== null && v.model !== null && (
              <div className="losses">
                <p>Average squared error (lower is better)</p>
                <p>
                  History alone<b>{v.baseline.toFixed(3)}</b>
                </p>
                <p>
                  With {f.name.toLowerCase()}
                  <b>{v.model.toFixed(3)}</b>
                </p>
              </div>
            )}
            <p>
              We look for eight or more later tests, both outcomes, four dates in each group and three switches.
              Error must fall by more than 0.01 overall, improve in two test weeks and stay lower after dropping any
              one test week. These are exploratory rules.
            </p>
            <p>
              {f.id === 'sleep'
                ? 'Sleep and wellbeing may be recalled together. This can overstate how useful the rating would be in the morning.'
                : 'Something else may influence both entries. A useful prediction still cannot establish a cause.'}
            </p>
          </div>
        )}
      </div>
      <div className="next-record">
        <h3>One useful check</h3>
        {next ? (
          <>
            <p>
              {next.why === 'outcome'
                ? 'The ' + missingName + ' for ' + shortDay(next.day) + ' is missing.'
                : next.why === 'priorFlare'
                  ? 'Was ' + shortDay(next.before) + ' a flare day?'
                  : f.name + ' is missing for ' + shortDay(next.before) + '.'}{' '}
              {!imported && 'Leave it blank if you’re unsure.'}
            </p>
            <ReviewLink
              day={next.why === 'outcome' ? next.day : next.before}
              section={next.why === 'earlier' ? f.section : o.section}
              metric={next.why === 'earlier' ? factorKey(f) : metricFor(o)}
            >
              {imported ? 'Review health data' : !c.rows.length ? 'Open check-in' : 'Review entry'}
            </ReviewLink>
          </>
        ) : exception ? (
          <>
            <p>{shortDay(exception.day)} went the other way. What else was different that day?</p>
            <Button className="soft-link" variant="ghost" onClick={() => openDay(exception.day)}>
              Review exception
            </Button>
          </>
        ) : (
          <p>Keep logging just these two answers as your routine varies.</p>
        )}
      </div>
    </aside>
  )
}
