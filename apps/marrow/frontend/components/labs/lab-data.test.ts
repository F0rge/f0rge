import { describe, expect, it } from 'vitest'
import type { Lab, LabMarker } from '@/lib/api/types'
import { flag, markerHistory, markersWithResults, numericSeries, reference, resultText } from './lab-data'

const alpha: LabMarker = {
  id: 1, catalog_id: 1, display_name: 'Alpha', canonical_name: 'alpha',
  value: 0, value_text: null, unit: 'unit', flag: 'low',
  ref_low: 0, ref_high: 1, ref_text: null,
}

function report(id: number, patch: Partial<LabMarker> = {}, review = false): Lab {
  return {
    id, lab_date: '2026-03-0' + id, name: 'Report', type: 'blood', lab_location: null,
    review_status: review ? 'needs_review' : 'confirmed', markers: [{ ...alpha, id, ...patch }],
    created_at: '', updated_at: '', source_kind: 'text', extraction_model: null, extraction_confidence: null,
    source_path: null, attachment_path: null, notes: null,
  }
}

describe('Lab results', () => {
  it('lists every report but charts only reviewed numbers with matching units in date order', () => {
    const reports = [report(4, { value: 3 }), report(3, { unit: 'another' }), report(2, {}, true), report(1),
      report(5, { value: null, value_text: 'Negative' })]
    const history = markerHistory(reports)
    expect([...history.keys()]).toEqual(['1'])
    const rows = history.get('1')!
    expect(rows.map(r => r.report)).toEqual([5, 4, 3, 2, 1])
    expect(numericSeries(rows, 'unit').map(p => p.value)).toEqual([0, 3])
    expect(numericSeries(rows, 'another').map(p => p.report)).toEqual([3])
    expect(rows[0].report).toBe(5)
  })
  it('uses the service flag, including zero and single-sided references', () => {
    expect(resultText(alpha)).toBe('0 unit')
    expect(resultText({ ...alpha, value: null, value_text: 'Negative', unit: null })).toBe('Negative')
    expect(reference(alpha)).toBe('0–1')
    expect(reference({ ...alpha, ref_high: null })).toBe('≥ 0')
    expect(reference({ ...alpha, ref_low: null, ref_high: 0 })).toBe('≤ 0')
    expect(reference({ ...alpha, ref_text: '< 7' })).toBe('< 7')
    expect(flag(alpha)).toBe('Low')
    expect(flag({ ...alpha, flag: 'unknown' })).toBeNull()
  })
  it('keeps older measured markers when the server catalogue is partial', () => {
    const catalog = [{ id: 2, display_name: 'Beta', canonical_name: 'beta', common_units: [] }]
    expect(markersWithResults(markerHistory([report(1)]), catalog).map(m => m.canonical_name)).toEqual(['alpha', 'beta'])
  })
})
