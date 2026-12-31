import type { ExtractedMarker, LabMarker, LabMarkerCreate } from '@/lib/api/types'
import type { Marker } from './lab-data'

export interface MarkerDraft {
  key: number
  catalog: number
  canonical: string
  name: string
  value: string
  text: string
  unit: string
  low: string
  high: string
  reference: string
  qualitative: boolean
}

export function markerDraft(key: number, m?: LabMarker | ExtractedMarker, preset?: Marker): MarkerDraft {
  return {
    key,
    catalog: m && 'catalog_id' in m ? m.catalog_id : preset?.id ?? 0,
    canonical: m ? ('canonical_name' in m ? m.canonical_name : m.canonical_match ?? m.proposed_canonical ?? '')
      : preset?.canonical_name ?? '',
    name: m?.display_name ?? preset?.display_name ?? '',
    value: m?.value?.toString() ?? '',
    text: m?.value_text ?? '',
    qualitative: m?.value == null && !!m?.value_text,
    unit: m?.unit ?? preset?.common_units[0] ?? '',
    low: m?.ref_low?.toString() ?? '',
    high: m?.ref_high?.toString() ?? '',
    reference: m?.ref_text ?? '',
  }
}

export function canonicalKey(name: string) {
  return name.trim().toLowerCase().replace(/[\s-]+/g, '_').replace(/[^a-z0-9_]/g, '')
}

function decimal(text: string) {
  const clean = text.trim().replace(',', '.')
  if (!clean) return null
  return /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(clean) ? Number(clean) : NaN
}

export type Issues = Partial<Record<keyof MarkerDraft, string>>

export function markerIssues(row: MarkerDraft) {
  const issues: Issues = {}
  if (!row.name.trim() || !(row.canonical || canonicalKey(row.name))) issues.name = 'Enter a marker name.'
  const value = decimal(row.value)
  if (row.qualitative) {
    if (!row.text.trim()) issues.text = 'Enter the result as written.'
  } else if (value == null || !Number.isFinite(value)) {
    issues.value = 'Enter a number or choose Text.'
  }
  const low = decimal(row.low)
  const high = decimal(row.high)
  if (low != null && !Number.isFinite(low)) issues.low = 'Enter a number.'
  if (high != null && !Number.isFinite(high)) issues.high = 'Enter a number.'
  if (low != null && high != null && high < low) issues.high = 'Check the upper limit.'
  return issues
}

export function markerPayload(row: MarkerDraft): LabMarkerCreate {
  return {
    catalog_id: row.catalog,
    canonical_name: row.canonical || canonicalKey(row.name),
    display_name: row.name.trim(),
    value: row.qualitative ? null : decimal(row.value),
    value_text: row.text.trim() || null,
    unit: row.unit.trim() || null,
    ref_low: decimal(row.low),
    ref_high: decimal(row.high),
    ref_text: row.reference.trim() || null,
  }
}
