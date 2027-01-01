import { describe, expect, it } from 'vitest'
import { markerDraft, markerPayload, markerIssues } from './marker-data'

describe('Lab marker entry', () => {
  it('accepts zero and decimal commas without truncating malformed values', () => {
    const row = { ...markerDraft(0), name: 'Alpha 2', value: '0', low: '0', high: '1,5' }
    expect(markerIssues(row)).toEqual({})
    expect(markerPayload(row)).toMatchObject({ catalog_id: 0, canonical_name: 'alpha_2', value: 0, ref_low: 0, ref_high: 1.5 })
    for (const value of ['1.2.3', '3 mg', '1e500', '', '<3', '1,000.00']) expect(markerIssues({ ...row, value }).value).toBeTruthy()
    expect(markerIssues({ ...row, low: '2' }).high).toBeTruthy()
  })
  it('retains the extracted identity and qualitative reference when reviewing a text result', () => {
    const row = markerDraft(3, { canonical_match: 'test_key', proposed_canonical: null, display_name: 'Test',
      value: null, value_text: 'Negative', unit: null, ref_low: null, ref_high: null, ref_text: 'Negative' })
    expect(row.qualitative).toBe(true)
    expect(markerIssues(row)).toEqual({})
    expect(markerPayload(row)).toMatchObject({ canonical_name: 'test_key', value: null, value_text: 'Negative', ref_text: 'Negative' })
  })
  it('rejects unfinished rows rather than dropping the entered fields', () => {
    expect(markerIssues({ ...markerDraft(1), unit: 'mg' })).toHaveProperty('name')
    expect(markerIssues({ ...markerDraft(1), name: 'Beta', qualitative: true })).toHaveProperty('text')
    expect(markerIssues({ ...markerDraft(1), name: 'Beta' })).toHaveProperty('value')
  })
})
