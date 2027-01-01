import type { Lab, LabMarker, LabMarkerCatalog } from '@/lib/api/types'

export type Marker = Pick<LabMarkerCatalog, 'id' | 'display_name' | 'canonical_name' | 'common_units'>
export interface Observation {
  report: number
  date: string
  review: boolean
  reading: LabMarker
}

export function markerHistory(reports: Lab[]) {
  const groups = new Map<string, Observation[]>()
  for (const lab of reports) {
    for (const reading of lab.markers) {
      const key = String(reading.catalog_id)
      const group = groups.get(key) ?? []
      group.push({ report: lab.id, date: lab.lab_date, review: lab.review_status === 'needs_review', reading })
      groups.set(key, group)
    }
  }
  for (const group of groups.values()) {
    group.sort((a, b) => b.date.localeCompare(a.date) || b.report - a.report)
  }
  return groups
}

export function markersWithResults(history: Map<string, Observation[]>, catalog: Marker[]) {
  const combined = new Map<string, Marker>()
  for (const [id, observations] of history) {
    const { catalog_id, canonical_name, display_name, unit } = observations[0].reading
    combined.set(id, { canonical_name, id: catalog_id, display_name, common_units: unit ? [unit] : [] })
  }
  for (const marker of catalog) combined.set(String(marker.id), marker)
  return Array.from(combined.values()).sort((a, b) =>
    Number(history.has(String(b.id))) - Number(history.has(String(a.id))) ||
      a.display_name.localeCompare(b.display_name))
}

export function numericSeries(points: Observation[], unit: string) {
  return points.flatMap(({ date, reading, review, report }) =>
    review || (reading.unit ?? '') !== unit || reading.value == null || !Number.isFinite(reading.value)
      ? [] : [{ date, report, reading, value: reading.value }]).reverse()
}

export function resultText(m: LabMarker) {
  return [m.value ?? m.value_text ?? '—', m.unit].filter(v => v != null && v !== '').join(' ')
}

export function reference(m: LabMarker) {
  if (m.ref_text) return m.ref_text
  if (m.ref_low != null && m.ref_high != null) return m.ref_low + '–' + m.ref_high
  if (m.ref_low != null) return '≥ ' + m.ref_low
  if (m.ref_high != null) return '≤ ' + m.ref_high
  return ''
}

export function flag(m: LabMarker) {
  return m.flag === 'low' ? 'Low' : m.flag === 'high' ? 'High' : m.flag === 'abnormal' ? 'Abnormal' : null
}
