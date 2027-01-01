import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'
import type { Tracker } from '@/lib/api/types'
import { TrackersCard } from './trackers-card'

const date = '2026-10-19'
const names = ['Alcohol units', 'Caffeine servings', 'Walk breaks', 'Outside', 'Archived']
const trackers: Tracker[] = names.map((name, id) => ({
  id,
  name,
  position: id,
  is_seed: id < 2,
  kind: id === 3 ? 'binary' : 'counter',
  archived: id === 4,
  icon: null,
  unit: null,
  created_at: date,
}))
const noop = () => {}

function render(alcoholUnits: number | null, caffeineServings: number | null, custom?: number) {
  const client = new QueryClient()
  client.setQueryData(['trackers', true], trackers)
  // Seeded tracker logs can lag behind the entry. They must never replace a missing answer.
  const values = [0, 1].map((tracker_id) => ({ tracker_id, value: 4 }))
  if (custom !== undefined) values.push({ tracker_id: 2, value: custom }, { tracker_id: 3, value: 0 })
  client.setQueryData(['tracker-values', date], values)
  const card = createElement(TrackersCard, {
    alcoholUnits,
    caffeineServings,
    date,
    collapsed: false,
    sick: false,
    hotShower: false,
    onAlcoholUnitsChange: noop,
    onCaffeineServingsChange: noop,
    onSickChange: noop,
    onHotShowerChange: noop,
    onToggleCollapsed: noop,
  })
  return renderToStaticMarkup(createElement(QueryClientProvider, { client }, card))
}

function button(html: string, label: string) {
  const tag = html.match(/<button\b[^>]*>/g)?.find((b) => b.includes('aria-label="' + label + '"'))
  expect(tag, label).toBeDefined()
  return tag ?? ''
}

describe('Check-in trackers', () => {
  it('distinguishes no reading from zero, even when a cached seed log has a value', () => {
    const html = render(null, 0)
    expect(button(html, 'Record zero for Alcohol units')).not.toMatch(
      /\sdisabled(?:=|\s|>)|aria-disabled="true"/,
    )
    expect(button(html, 'Increase Alcohol units')).not.toMatch(/\sdisabled(?:=|\s|>)|aria-disabled="true"/)
    expect(html).not.toContain('Record zero for Caffeine servings')
    expect(html).toContain('aria-label="Caffeine servings: 0"')
    expect(button(html, 'Decrease Caffeine servings')).toMatch(/\sdisabled(?:=|\s|>)|aria-disabled="true"/)
    expect(button(html, 'Increase Caffeine servings')).not.toMatch(/\sdisabled(?:=|\s|>)|aria-disabled="true"/)
    expect(render(0, null)).toContain('Record zero for Caffeine servings')
  })

  it('stops both entry counters at ten and leaves custom counters independent', () => {
    const html = render(10, 10, 10)
    for (const name of names.slice(0, 2)) {
      expect(button(html, 'Increase ' + name)).toMatch(/\sdisabled(?:=|\s|>)|aria-disabled="true"/)
      expect(button(html, 'Decrease ' + name)).not.toMatch(/\sdisabled(?:=|\s|>)|aria-disabled="true"/)
    }
    expect(button(html, 'Increase Walk breaks')).not.toMatch(/\sdisabled(?:=|\s|>)|aria-disabled="true"/)
    expect(button(render(9, 9, 99), 'Increase Walk breaks')).toMatch(
      /\sdisabled(?:=|\s|>)|aria-disabled="true"/,
    )
    expect(html).not.toContain('Archived')
  })

  it('shows missing and explicitly negative custom answers separately', () => {
    const empty = render(null, null)
    expect(empty).toContain('Record zero for Walk breaks')
    expect(button(empty, 'Outside: No')).toContain('aria-pressed="false"')
    expect(button(empty, 'Outside: Yes')).toContain('aria-pressed="false"')
    const logged = render(0, 0, 0)
    expect(logged).not.toContain('Record zero')
    expect(button(logged, 'Outside: No')).toContain('aria-pressed="true"')
  })
})
