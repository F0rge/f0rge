import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'
import type { Entry } from '@/lib/api/types'
import { EntryRows } from './entry-rows'

const date = '2026-03-26'
function render({ entry, value, doses = 0, pending = false, review = true }: {
  entry?: Entry; value?: number; doses?: number; pending?: boolean; review?: boolean
} = {}) {
  const client = new QueryClient()
  client.setQueryData(['trackers', true], [{ id: 21, name: 'Walks', kind: 'counter', unit: 'laps' }])
  if (!pending) client.setQueryData(['tracker-values', date], value == null ? [] : [{ tracker_id: 21, value }])
  client.setQueryData(['protocol', date], { items: [{ name: 'Course', doses_per_day: 3, doses_taken: doses }] })
  for (const key of ['symptom', 'diet-tag', 'medication', 'supplement']) {
    client.setQueryData([key + '-catalog', true], [])
  }
  return renderToStaticMarkup(createElement(QueryClientProvider, { client },
    createElement(EntryRows, { date, entry, review })))
}

describe('History day records', () => {
  it('only declares an empty date once independent logs are loaded, ignoring planned doses', () => {
    const loading = render({ pending: true })
    expect(loading).toContain('Loading details')
    expect(loading).not.toContain('No entry')
    expect(render()).toContain('No entry')
  })

  it('displays saved zero tracker readings even without an entry', () => {
    const html = render({ value: 0 })
    expect(html).toContain('0 laps')
    expect(html).toContain('?jump=trackers')
    expect(html).not.toContain('No entry')
    expect(render({ value: 4, review: false })).toContain('Review entry')
  })

  it('displays dose logs even without an entry', () => {
    const html = render({ doses: 2 })
    expect(html).toContain('2 of 3 doses')
    expect(html).toContain('?jump=protocol')
    expect(html).not.toContain('No entry')
  })

  it('shows both the daily symptom score and each timed reading', () => {
    const entry: Entry = {
      id: 1, schema_version: 4, entry_time: null, period_of_day: null, overall: null, bloating: null,
      stool_normal: null, stool_type: null, stool_status: null, bristol_type: null, stool_completeness: null,
      joint_pain: 0, neuro: 0, sleep_quality: null, stress: null, diet_risk: '', sick: false,
      hot_shower: false, notes: null, alcohol_units: null, caffeine_servings: null, photos: [],
      photo_derived_flags: [], user_added_flags: [], created_at: date, updated_at: date,
      photo_signal: {
        flags: [], sources: {}, scores: { histamine_load: 0, fodmap_count: 0, gluten_count: 0, dairy_count: 0 },
      },
      date, supplements: '', medications: [], effective_flags: [], symptoms_json: { ache: 8 },
      symptom_events: [{ key: 'ache', severity: 5, time: '10:00' }, { key: 'ache', severity: 7, time: '14:30' }],
    }
    for (const review of [true, false]) {
      const html = render({ entry, review })
      expect(html).toContain('8/10')
      expect(html).toContain('5/10 at 10:00, 7/10 at 14:30')
    }
  })
})
