'use client'

import { Card, CardContent, FetchError } from '@f0rge/ui'
import { useTrackers, useEntryTrackerValues, useUpsertTrackerValue } from '@/lib/api/hooks'
import { CheckinCardHeader } from '@/components/checkin/checkin-card-header'
import type { CheckinCardCollapseProps } from '@/components/checkin/checkin-card-collapse'
import { TrackerRow } from './components/TrackerRow'

interface TrackersCardProps extends CheckinCardCollapseProps {
  alcoholUnits: number | null
  onAlcoholUnitsChange: (v: number) => void
  caffeineServings: number | null
  onCaffeineServingsChange: (v: number) => void
  sick: boolean
  onSickChange: (v: boolean) => void
  hotShower: boolean
  onHotShowerChange: (v: boolean) => void
  date: string
}

// Entry fields are authoritative for the four standard trackers. A null count
// means unanswered, even if an older separate tracker log contains a value.
function entryControl(name: string, props: TrackersCardProps) {
  switch (name) {
    case 'Alcohol units':
      return { value: props.alcoholUnits, onChange: props.onAlcoholUnitsChange, max: 10 }
    case 'Caffeine servings':
      return { value: props.caffeineServings, onChange: props.onCaffeineServingsChange, max: 10 }
    case 'Sick':
      return { value: Number(props.sick), onChange: (v: number) => props.onSickChange(v === 1) }
    case 'Hot shower':
      return { value: Number(props.hotShower), onChange: (v: number) => props.onHotShowerChange(v === 1) }
  }
}

export function TrackersCard(props: TrackersCardProps) {
  const { date, collapsed, onToggleCollapsed } = props
  const catalog = useTrackers(true)
  const trackers = (catalog.data ?? [])
    .filter((t) => !t.archived)
    .sort((a, b) => a.position - b.position || a.name.localeCompare(b.name))
    .map((tracker) => ({ tracker, control: tracker.is_seed ? entryControl(tracker.name, props) : undefined }))
  const custom = trackers.some((row) => !row.control)
  const answers = useEntryTrackerValues(custom ? date : '')
  const upsert = useUpsertTrackerValue(date)

  return (
    <Card className="h-full">
      <CheckinCardHeader title="Trackers" tier="custom" {...{ collapsed, onToggleCollapsed }} />
      {!collapsed && (
        <CardContent className="p-0">
          {catalog.isPending ? (
            <p role="status" className="text-sm text-muted-foreground">
              Loading trackers…
            </p>
          ) : catalog.isError ? (
            <FetchError message="Couldn’t load your trackers." onRetry={() => void catalog.refetch()} />
          ) : !trackers.length ? (
            <p className="text-sm text-muted-foreground">No active trackers.</p>
          ) : (
            <ul className="grid gap-3.5">
              {trackers.map(({ tracker, control }) => {
                if (control) return <TrackerRow key={tracker.id} tracker={tracker} {...control} />
                if (!answers.data) return null
                return (
                  <TrackerRow
                    key={tracker.id}
                    tracker={tracker}
                    value={answers.data.find((row) => row.tracker_id === tracker.id)?.value ?? null}
                    onChange={(value) => upsert.mutate({ trackerId: tracker.id, value })}
                  />
                )
              })}
            </ul>
          )}
          {custom && answers.isPending && (
            <p role="status" className="mt-3 text-sm text-muted-foreground">
              Loading custom entries…
            </p>
          )}
          {custom && answers.isError && (
            <FetchError message="Couldn’t load your custom entries." onRetry={() => void answers.refetch()} />
          )}
        </CardContent>
      )}
    </Card>
  )
}
