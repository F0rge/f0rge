import { moveDay, validDay } from '@/lib/checkin/week'
import { parseHealthImportText, type HealthMetricSample } from '@/lib/health-import/parse-health-file'

/** Match the import endpoint's partial updates when a file contains several rows per day. */
export function reviewHealthFile(text: string, name: string) {
  const result = parseHealthImportText(text, name.toLowerCase())
  if (!result.ok) return result
  const days = new Map<string, HealthMetricSample>()
  for (const sample of result.samples) {
    if (!validDay(sample.date, '9999-12-31')) {
      return { ok: false as const, error: 'One or more dates do not exist. Correct the file and try again.' }
    }
    days.set(sample.date, { ...days.get(sample.date), ...sample, source: 'manual_import' })
  }
  return {
    ok: true as const,
    samples: [...days.values()].sort((a, b) => b.date.localeCompare(a.date)),
  }
}

interface Measurements {
  date: string
  sleep_hours?: number | null
  steps?: number | null
  hrv_mean?: number | null
  resting_hr?: number | null
  spo2?: number | null
  active_minutes?: number | null
  wrist_temp_deviation?: number | null
}

export function measurementSummary(row: Measurements) {
  return [
    row.sleep_hours != null && `${row.sleep_hours}h sleep`,
    row.steps != null && `${row.steps.toLocaleString()} steps`,
    row.hrv_mean != null && `HRV ${row.hrv_mean} ms`,
    row.resting_hr != null && `${row.resting_hr} bpm at rest`,
    row.spo2 != null && `SpO₂ ${row.spo2}%`,
    row.active_minutes != null && `${row.active_minutes} min active`,
    row.wrist_temp_deviation != null && `Wrist temperature change ${row.wrist_temp_deviation} °C`,
  ].filter(Boolean).join(' · ') || 'Additional sleep or heart rate measurements'
}

export function comparisonLink(rows: Measurements[], today: string) {
  for (const row of rows) {
    if (row.date > today) continue
    const factor = row.sleep_hours != null ? 'duration' : row.steps != null && row.date < today ? 'steps' : null
    if (!factor) continue
    const until = factor === 'duration' ? row.date : moveDay(row.date, 1)
    return `/signals?tab=patterns&outcome=good&factor=${factor}&until=${until}`
  }
}
