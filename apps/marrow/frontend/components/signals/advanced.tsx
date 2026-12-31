import { Tabs, TabsList, TabsTrigger } from '@f0rge/ui'
import { useSignals } from '@/lib/api/hooks/signals'
import { navigate, type Route } from '@/lib/signals/query'
import { shift, valid } from '@/lib/signals/calendar'
import { SignalsHeaderControls } from './header-controls'
import { SignalsFetchStatus, SignalsTabPanels } from './signals-panels'

export function Advanced({ route }: { route: Route }) {
  const { params, today } = route
  const endValue = params.get('end')
  const startValue = params.get('start')
  const end = valid(endValue, today) ? endValue : today
  const start = valid(startValue, end) ? startValue : shift(end, -90)
  const tab = params.get('tab')
  const outcome = route.outcome || 'overall'
  const query = useSignals(outcome, start, end)
  const data = query.isPlaceholderData ? undefined : query.data
  const direction =
    data?.trends.series.find((s) => s.key === outcome)?.good_direction ??
    (outcome === 'sick' || outcome.startsWith('sym_') ? 'down' : null)
  return (
    <section className="advanced-signals" aria-label="Advanced analysis">
      <div className="advanced-controls">
        <h2>Advanced analysis</h2>
        <SignalsHeaderControls
          start={start}
          end={end}
          outcome={outcome}
          onRangeChange={(a, b) => navigate({ start: a, end: b })}
          onOutcomeChange={(value) => navigate({ outcome: value })}
        />
      </div>
      <Tabs
        value={tab === 'drivers' || tab === 'trends' ? tab : 'today'}
        onValueChange={(value) => {
          if (value) navigate({ tab: value, start, end, outcome })
        }}
        className="gap-5"
      >
        <TabsList className="grid w-full grid-cols-3">
          <TabsTrigger value="today">Today</TabsTrigger>
          <TabsTrigger value="drivers">Drivers</TabsTrigger>
          <TabsTrigger value="trends">Trends</TabsTrigger>
        </TabsList>
        <SignalsFetchStatus
          isPending={query.isPending || query.isPlaceholderData}
          isFetching={query.isFetching}
          isError={query.isError}
          hasData={!!data}
          computing={!!data && query.computing}
          computingTimedOut={query.computingTimedOut}
          computeError={query.computeError}
          onRetry={() => void query.refetch()}
        />
        {data && !query.computing && <SignalsTabPanels data={data} goodDirection={direction} />}
      </Tabs>
    </section>
  )
}
