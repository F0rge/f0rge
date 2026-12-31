import { Horizon } from '@/components/checkin/horizon'
import { shortDay } from '@/lib/signals/calendar'
import { labelFor, type Reading } from '@/lib/signals/measurements'
import type { SymptomCatalogItem } from '@/lib/api/types'
import { ReviewLink } from './review-link'

interface ObservedProps {
  entry: Reading
  earlier: Reading
  date: string
  prior: string
  symptoms: SymptomCatalogItem[]
}

export function ObservedDay({ entry, earlier, date, prior, symptoms }: ObservedProps) {
  const flare =
    entry.flare === undefined
      ? 'Not recorded'
      : !entry.flare
        ? 'No'
        : earlier.flare === false
          ? 'Started'
          : earlier.flare
            ? 'Ongoing'
            : 'Yes'
  const score = entry.overall
  const episodeName = (key: string) => symptoms.find((s) => s.key === key)?.label ?? key
  const episodes = [...(entry.entry?.symptom_events ?? [])].sort((a, b) =>
    (a.time ?? '').localeCompare(b.time ?? ''),
  )
  return (
    <section className="observed-day" aria-label="Selected day">
      <div className="wellbeing-answer">
        {score !== undefined && <Horizon level={score} />}
        <div>
          <span>Wellbeing</span>
          <h3>{labelFor(entry, 'overall')}</h3>
        </div>
      </div>
      {entry.entry ? (
        <dl>
          <div>
            <dt>Flare</dt>
            <dd>{flare}</dd>
          </div>
          <div>
            <dt>Stress</dt>
            <dd>{labelFor(entry, 'stress')}</dd>
          </div>
          <div>
            <dt>Bloating</dt>
            <dd>{labelFor(entry, 'bloating')}</dd>
          </div>
          {entry.sick !== undefined && (
            <div>
              <dt>Felt sick</dt>
              <dd>{entry.sick ? 'Yes' : 'No'}</dd>
            </div>
          )}
          {Object.entries(entry.symptoms ?? {}).map(([key, v]) => (
            <div key={key}>
              <dt>{episodeName(key)}</dt>
              <dd>{v}/10</dd>
            </div>
          ))}
        </dl>
      ) : (
        <p>No check-in for this date.</p>
      )}
      {episodes.length > 0 && (
        <div className="observed-times">
          {episodes.map((s, i) => (
            <p key={i}>
              {s.time} {episodeName(s.key)} {s.severity}/10
            </p>
          ))}
        </div>
      )}
      {entry.entry?.notes?.trim() && <p className="observed-note">{entry.entry.notes}</p>}
      <ReviewLink day={date} section="wellbeing" metric={entry.flare ? 'flare' : 'overall'}>
        {entry.entry ? 'Edit check-in' : 'Start check-in'}
      </ReviewLink>
      {entry.flare && earlier.flare === undefined && (
        <div className="missing-prior">
          <p>Was {shortDay(prior)} a flare day? That tells us whether this was a new episode.</p>
          <ReviewLink day={prior} section="wellbeing" metric="flare">
            {'Review ' + shortDay(prior)}
          </ReviewLink>
        </div>
      )}
    </section>
  )
}
