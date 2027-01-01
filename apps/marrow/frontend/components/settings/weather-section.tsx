'use client'

import { Button, FetchError, formatDisplayDate, formatLocalDate } from '@f0rge/ui'
import { toast } from 'sonner'
import { RefreshCw } from 'lucide-react'
import { useTriggerWeatherFetch, useWeatherSummary } from '@/lib/api/hooks'
import { ApiError, handleMutationError } from '@f0rge/ui/api'
import { SettingsNext, SettingsSection } from './settings-section'

export function WeatherSection() {
  const weatherFetch = useTriggerWeatherFetch()
  const summary = useWeatherSummary(formatLocalDate(new Date()))

  const handleWeatherFetch = async () => {
    try {
      await weatherFetch.mutateAsync()
      toast.success('Weather data fetched')
    } catch (err) {
      handleMutationError(err, 'Weather fetch failed')
    }
  }

  return (
    <SettingsSection title="Daily weather">
      <p className="text-sm text-muted-foreground">
        Marrow saves one Open-Meteo snapshot when you check in. If the weather is missing today, try again.
      </p>
      {summary.data ? (
        <dl className="flex flex-wrap justify-between gap-3 border-y border-border py-3">
          <dt>{formatDisplayDate(summary.data.date)}</dt>
          <dd>{summary.data.temp_mean.toFixed(1)} °C · {Math.round(summary.data.humidity_mean)}% humidity</dd>
        </dl>
      ) : summary.isError && (
        summary.error instanceof ApiError && summary.error.status === 404
          ? <p className="text-sm text-muted-foreground">No snapshot for today yet.</p>
          : <FetchError message="Could not load today’s weather." onRetry={() => summary.refetch()} />
      )}
      <Button
        type="button"
        onClick={handleWeatherFetch}
        disabled={weatherFetch.isPending}
      >
        <RefreshCw className={`size-4 ${weatherFetch.isPending ? 'animate-spin' : ''}`} />
        {weatherFetch.isPending ? 'Fetching…' : 'Fetch now'}
      </Button>
      <SettingsNext href="/settings?panel=sources">Data sources</SettingsNext>
    </SettingsSection>
  )
}
