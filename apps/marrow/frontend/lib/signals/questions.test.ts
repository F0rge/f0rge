import { expect, it } from 'vitest'
import { comparisonLink, followQuestion } from './questions'
import type { Hypothesis } from '@/lib/api/types'

const outcome = { id: 'bad', name: 'Bad days' }
const factor = { id: 'tag-cheese', name: 'Cheese' }
const question: Hypothesis = {
  id: '1',
  slug: 'bad-days-and-cheese',
  title: 'Bad days and cheese',
  status: 'live',
  layer: null,
  kill_test: null,
  next_move: null,
  last_evidence: null,
  cite: null,
  sort_order: 0,
  created_at: '',
  updated_at: '',
}

it('only reconstructs internal compare links and strips unrecognised values and redirects', () => {
  expect(comparisonLink('https://example.com/signals?tab=patterns')).toBeNull()
  expect(comparisonLink('javascript:alert(42)')).toBeNull()
  expect(comparisonLink('/signals?tab=drivers&outcome=good&factor=sleep')).toBeNull()
  expect(
    comparisonLink('/signals?tab=patterns&outcome=good&factor=sleep&window=10000&next=https://example.com'),
  ).toBe('/signals?tab=patterns&outcome=good&factor=sleep')
})

it('preserves the comparison window, avoids slug conflicts and recognises an existing saved question', () => {
  const { data } = followQuestion(outcome, factor, 28, [question])
  expect(data.slug).toBe('bad-days-and-cheese-2')
  expect(data.cite).toBe('/signals?tab=patterns&outcome=bad&factor=tag-cheese&window=28')
  const existing = { ...question, cite: data.cite ?? null }
  expect(followQuestion(outcome, factor, 28, [existing]).existing).toEqual(existing)
  expect(followQuestion(outcome, factor, 7, [existing]).existing).toBeUndefined()
  expect(followQuestion({ ...outcome, name: 'A'.repeat(200) }, factor, 28, []).data.slug).toHaveLength(63)
})
