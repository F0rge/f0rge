'use client'

import { useMemo, useRef, useState } from 'react'
import { toast } from 'sonner'
import { Download, Upload } from 'lucide-react'
import { Button, FetchError, formatDisplayDate, formatLocalDate } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { useHealthMetricsRange, useImportHealthSamples } from '@/lib/api/hooks'
import { HEALTH_CSV_TEMPLATE, type HealthMetricSample } from '@/lib/health-import/parse-health-file'
import { moveDay } from '@/lib/checkin/week'
import { SettingsNext, SettingsSection } from './settings-section'
import { comparisonLink, measurementSummary, reviewHealthFile } from './health-review'

function downloadTemplate() {
  const blob = new Blob([HEALTH_CSV_TEMPLATE], { type: 'text/csv;charset=utf-8' })
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = 'marrow-health-import.csv'
  link.click()
  URL.revokeObjectURL(url)
}

interface Review {
  name: string
  samples: HealthMetricSample[]
}

export function HealthDataSection() {
  const input = useRef<HTMLInputElement>(null)
  const [reading, setReading] = useState(false)
  const [review, setReview] = useState<Review | null>(null)
  const [error, setError] = useState('')
  const [limit, setLimit] = useState(7)
  const [days, setDays] = useState(30)
  const today = useMemo(() => formatLocalDate(new Date()), [])
  const recent = useHealthMetricsRange(moveDay(today, 1 - days), today)
  const rows = [...(recent.data ?? [])].sort((a, b) => b.date.localeCompare(a.date))
  const comparison = comparisonLink(rows, today)
  const importSamples = useImportHealthSamples()
  const busy = reading || importSamples.isPending

  async function read(file: File) {
    setError('')
    setReview(null)
    if (!/\.(csv|json)$/i.test(file.name)) {
      setError('Choose a CSV or JSON file.')
      return
    }
    if (file.size > 5 * 1024 * 1024) {
      setError('Choose a file up to 5 MB. Split larger exports into smaller files.')
      return
    }
    setReading(true)
    try {
      const result = reviewHealthFile(await file.text(), file.name)
      if (!result.ok) {
        setError(result.error)
        return
      }
      setReview({ name: file.name, samples: result.samples })
      requestAnimationFrame(() => document.getElementById('review-import')?.focus())
    } catch (err) {
      if (!(err instanceof Error)) throw err
      setError('Could not read the file. Try another CSV or JSON file.')
    } finally {
      setReading(false)
    }
  }

  async function confirmImport() {
    if (!review || busy) return
    try {
      const result = (await importSamples.mutateAsync(review.samples)) as { dates_upserted: number }
      toast.success(`Imported ${result.dates_upserted} day${result.dates_upserted === 1 ? '' : 's'}`)
      setReview(null)
      setLimit(7)
      requestAnimationFrame(() => document.getElementById('health-imported')?.focus())
    } catch (err) {
      handleMutationError(err, 'Could not import measurements')
    }
  }

  return (
    <>
      <SettingsSection title="Import daily measurements">
        <p>Bring sleep, step count, heart rate and other measurements into Marrow.</p>
        <div className="flex flex-wrap gap-3">
          <Button type="button" disabled={busy} onClick={() => input.current?.click()}>
            <Upload className="size-4" />
            {reading ? 'Reading…' : 'Upload CSV or JSON'}
          </Button>
          <Button type="button" variant="outline" onClick={downloadTemplate}>
            <Download className="size-4" />
            Download CSV template
          </Button>
          <input
            ref={input}
            type="file"
            hidden
            aria-label="Health data file"
            accept=".csv,.json,text/csv,application/json"
            onChange={(event) => {
              const file = event.currentTarget.files?.[0]
              event.currentTarget.value = ''
              if (file) void read(file)
            }}
            disabled={busy}
          />
        </div>
        {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
      </SettingsSection>
      {review && (
        <SettingsSection id="review-import" title="Review import">
          <p>{review.name}</p>
          <p className="text-sm text-muted-foreground">
            For matching dates, only measurements included in the file will change.
          </p>
          <ul className="divide-y divide-border text-sm">
            {review.samples.slice(0, 3).map((sample) => (
              <li key={sample.date} className="py-2">
                <time dateTime={sample.date}>{formatDisplayDate(sample.date)}</time>
                <p className="text-muted-foreground">{measurementSummary(sample)}</p>
              </li>
            ))}
          </ul>
          {review.samples.length > 3 && <p className="text-sm text-muted-foreground">Showing the three latest dates.</p>}
          <div className="flex flex-wrap gap-2">
            <Button type="button" disabled={busy} onClick={confirmImport}>
              {busy ? 'Importing…' : `Import ${review.samples.length} day${review.samples.length === 1 ? '' : 's'}`}
            </Button>
            <Button type="button" variant="outline" disabled={busy} onClick={() => setReview(null)}>Cancel</Button>
          </div>
        </SettingsSection>
      )}
      <SettingsSection id="health-imported" title="Imported measurements">
        <p className="text-sm text-muted-foreground">Last {days} days</p>
        {comparison ? <SettingsNext href={comparison}>Compare in Signals</SettingsNext> :
          rows.some((row) => row.date === today && row.steps != null) && (
            <p className="text-sm text-muted-foreground">Signals compares today’s steps with tomorrow’s check-in.</p>
          )}
        {recent.isError ? (
          <FetchError message="Could not load health data." onRetry={() => recent.refetch()} />
        ) : recent.isLoading ? (
          <div className="h-20 animate-pulse rounded-lg bg-muted" />
        ) : rows.length ? (
          <ul className="divide-y divide-border text-sm">
            {rows.slice(0, limit).map((row) => (
              <li key={row.date} className="flex flex-wrap items-baseline justify-between gap-2 py-3">
                <time dateTime={row.date}>{formatDisplayDate(row.date)}</time>
                <span className="text-muted-foreground">{measurementSummary(row)}</span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-sm text-muted-foreground">No measurements in this period.</p>
        )}
        <div className="flex flex-wrap gap-2">
          {rows.length > limit && (
            <Button variant="outline" type="button" onClick={() => setLimit(limit + 14)}>Show more</Button>
          )}
          <Button type="button" variant="ghost" onClick={() => setDays(days + 90)} disabled={recent.isFetching}>
            Include earlier dates
          </Button>
        </div>
      </SettingsSection>
    </>
  )
}
