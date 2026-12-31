import { createElement } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { describe, expect, it } from 'vitest'
import type { MedicationIntake } from '@/lib/api/types'
import { MedicationsCard } from './cards/medications-card'
import { saveIntake } from './medication-quick-add-dialog'

const doses: MedicationIntake[] = [
  { key: 'a', time: '09:45', dose: 'One', reason: 'Example' },
  { key: 'b', time: '11:50' },
]

describe('Medication intakes', () => {
  it('offers active choices and editable existing intakes even when archived in the catalog', () => {
    const client = new QueryClient()
    client.setQueryData(
      ['medication-catalog', true],
      [
        { key: 'a', label: 'First', archived: true },
        { key: 'b', label: 'Second', archived: false },
      ],
    )
    const html = renderToStaticMarkup(
      createElement(
        QueryClientProvider,
        { client },
        createElement(MedicationsCard, {
          value: doses,
          onChange: () => {},
          collapsed: false,
          onToggleCollapsed: () => {},
        }),
      ),
    )
    expect(html).toContain('Edit </span>09:45</span><span>First, One, Example')
    expect(html).toContain('Edit </span>11:50</span><span>Second')
    expect(html).not.toContain('>First</button>')
    expect(html).toContain('>Second</button>')
  })
  it('stores the chosen time and reorders without changing the existing list', () => {
    const result = saveIntake(doses, 1, { key: 'b', time: '07:10', dose: ' One ', reason: '   ' })
    expect(result.items).toEqual([{ key: 'b', time: '07:10', dose: 'One' }, doses[0]])
    expect(doses[1].time).toBe('11:50')
  })
  it('allows different medications together and distinct times for the same medication', () => {
    expect(saveIntake(doses, null, { key: 'a', time: '11:50' }).items).toHaveLength(3)
    expect(saveIntake(doses, 0, { ...doses[0], dose: 'Two' }).items?.[0].dose).toBe('Two')
    expect(saveIntake(doses, null, doses[0]).error).toMatch(/already recorded/)
    expect(saveIntake(doses, 1, doses[0]).error).toMatch(/already recorded/)
  })
  it('rejects missing and invalid wall-clock times and accepts midnight', () => {
    for (const time of [undefined, '', '11:62', '24:00', '3:00']) {
      expect(saveIntake(doses, null, { key: 'a', time }).error).toMatch(/time/)
    }
    expect(saveIntake(doses, null, { key: 'a', time: '00:00' }).items?.[0].time).toBe('00:00')
  })
})
