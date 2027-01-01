import { describe, expect, it } from 'vitest'
import { readPanel, searchSettings, settings, settingsUrl } from './settings-index'

const matches = (query: string) => searchSettings(query).flat().flatMap((group) => group.items)

describe('settings directory', () => {
  it('lists every setting once, even when search is cleared', () => {
    expect(matches('   ').sort()).toEqual(Object.keys(settings).sort())
  })

  it('finds controls by function across titles, headings and aliases', () => {
    expect(matches('  mCp   access ')).toEqual(['tokens'])
    expect(matches('social privacy')).toEqual(['visibility'])
    expect(matches('REPLAY tour')).toEqual(['onboarding'])
    expect(matches('supplements')).toEqual(['customize'])
    expect(matches('motion')).toEqual(['appearance'])
    expect(matches('unrelated')).toEqual([])
  })

  it('keeps queries inside the search field and preserves existing deep links', () => {
    const query = 'pixel &panel=logout'
    const url = new URL(settingsUrl(query, 'appearance'), 'https://example.test')
    expect(url.searchParams.get('q')).toBe(query)
    expect(url.searchParams.getAll('panel')).toEqual(['appearance'])
    expect(settingsUrl('', 'account')).toBe('/account')
    expect(settingsUrl('', 'tags')).toBe('/people/tags')
    expect(settingsUrl()).toBe('/settings')
  })

  it('only opens known inline panels', () => {
    expect(readPanel('visibility')).toBe('visibility')
    expect(readPanel('account')).toBeNull()
    expect(readPanel('constructor')).toBeNull()
    expect(readPanel(null)).toBeNull()
  })
})
