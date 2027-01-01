import { PinnedMarkers } from '@/components/labs/pinned-markers'
import type { SignalsTrendSeries } from '@/lib/api/types/signals'
import { SignalsTrendCard } from './trend-card'

export function SignalsTrendGrid({ series }: { series: SignalsTrendSeries[] }) {
  return (
    <div className="space-y-5">
      <PinnedMarkers />
      {series.length ? (
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          {series.map((s) => (
            <SignalsTrendCard key={s.key} series={s} />
          ))}
        </div>
      ) : (
        <p className="py-4 text-sm text-muted-foreground">No trend data available.</p>
      )}
    </div>
  )
}
