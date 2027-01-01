import { describe, expect, it } from 'vitest'
import type { Entry } from '@/lib/api/types'
import { resolveEmptyDayDefaults } from './checkin-board-defaults'
import { entryDraft, revise } from './entry-draft'

const date = '2026-12-31'
const ready = { defaultsReady: true, defaultSupplements: 'example', defaultSymptoms: { example: 0 } }
const defaults = resolveEmptyDayDefaults(ready)

describe('Daybook drafts', () => {
  it('waits for loaded catalogs and keeps zero severities', () => {
    expect(resolveEmptyDayDefaults({ ...ready, defaultsReady: false })).toEqual({
      supplements: '',
      symptoms: {},
    })
    const draft = entryDraft(date, null, defaults)
    expect(draft.supplements).toBe('example')
    expect(draft.symptoms_json).toEqual({ example: 0 })
    expect(draft.flare).toBeNull()
    expect(draft.meals_complete).toBeNull()
    expect(draft.alcohol_units).toBeNull()
  })
  it('keeps existing answers, including empty selections, separate from defaults', () => {
    const saved = {
      date,
      supplements: '',
      symptoms_json: {},
      user_added_flags: [],
      diet_risk: 'derived',
      flare: false,
      meals_complete: false,
      alcohol_units: 0,
    } as unknown as Entry
    expect(entryDraft(date, saved, defaults)).toMatchObject({
      supplements: '',
      symptoms_json: {},
      diet_risk: '',
      flare: false,
      meals_complete: false,
      alcohol_units: 0,
    })
  })
  it('retains the snapshot for undo and clears dependent fields when stool status changes', () => {
    const first = entryDraft(date, null, defaults)
    const next = revise(first, { stool_status: 'abnormal', bristol_type: 3, stool_completeness: 'complete' })
    expect(revise(next, { stool_status: 'none' })).toMatchObject({
      bristol_type: null,
      stool_completeness: null,
    })
    expect(next.bristol_type).toBe(3)
    expect(first.stool_status).toBeNull()
  })
})
