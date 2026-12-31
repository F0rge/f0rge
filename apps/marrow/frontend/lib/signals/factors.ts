import type { DietTagCatalogItem } from '@/lib/api/types'
import type { Journal } from './measurements'
import type { Factor } from './patterns'
export function factors(tags: DietTagCatalogItem[], entries: Journal, target: string): Factor[] {
  const choices: Factor[] = [
    {
      id: 'sleep',
      name: 'Sleep quality',
      lag: 0,
      section: 'wellbeing',
      yes: 'Good or great sleep',
      no: 'OK or worse sleep',
      rule: 'Last night’s sleep rating comes from the check-in for the following day. It may also reflect how you felt when logging.',
      get: (e) => (e.sleep === undefined ? undefined : e.sleep >= 3),
    },
    {
      id: 'priorStress',
      name: 'Stress',
      lag: 1,
      section: 'wellbeing',
      yes: 'High or severe stress',
      no: 'Lower stress',
      rule: 'High or Severe stress compared with None, Low or Med on the preceding calendar day.',
      get: (e) => (e.stress === undefined ? undefined : e.stress >= 3),
    },
    {
      id: 'coffee',
      name: 'Caffeine',
      section: 'trackers',
      lag: 1,
      yes: 'Some caffeine',
      no: 'No caffeine',
      rule: 'A logged serving compared with zero on the previous day. Older check-ins may have used zero as the default.',
      get: (e) => (e.coffee === undefined ? undefined : e.coffee > 0),
    },
    {
      id: 'alcohol',
      name: 'Alcohol',
      section: 'trackers',
      lag: 1,
      yes: 'Some alcohol',
      no: 'No alcohol',
      rule: 'A positive amount compared with zero on the previous day. Older check-ins may have used zero as the default.',
      get: (e) => (e.alcohol === undefined ? undefined : e.alcohol > 0),
    },
    {
      id: 'shower',
      name: 'Hot shower',
      section: 'trackers',
      lag: 1,
      yes: 'Hot shower',
      no: 'No hot shower logged',
      rule: 'Check-ins marked Hot shower compared with other check-ins the previous day. An unmarked check-in may be incomplete.',
      get: (e) => e.hotShower,
    },
  ]
  const readings = Object.values(entries)
  if (readings.some((r) => r.duration !== undefined))
    choices.push({
      id: 'duration',
      name: 'Sleep duration',
      lag: 0,
      section: null,
      yes: 'At least 7 hours',
      no: 'Under 7 hours',
      rule: 'Imported sleep duration, grouped at seven hours for this comparison only.',
      get: (r) => (r.duration === undefined ? undefined : r.duration >= 7),
    })
  if (readings.some((r) => r.steps !== undefined))
    choices.push({
      id: 'steps',
      name: 'Step count',
      lag: 1,
      section: null,
      yes: 'At least 7,000 steps',
      no: 'Under 7,000 steps',
      rule: 'Imported step totals, grouped at 7,000 steps for this comparison only.',
      get: (r) => (r.steps === undefined ? undefined : r.steps >= 7000),
    })
  for (const tag of tags.filter((t) => !t.archived)) {
    choices.push({
      id: 'tag-' + tag.key,
      name: tag.label,
      yes: tag.label + ' tag',
      no: 'No ' + tag.label.toLowerCase() + ' tag',
      section: 'food',
      lag: 1,
      rule: 'Tags you add by hand count directly. Other days need a completed meal log. A missing tag doesn’t prove the ingredient was absent.',
      get: (e) => {
        if (e.addedTags?.has(tag.key)) return true
        if (!e.completeMeals) return undefined
        return e.derivedTags?.has(tag.key)
      },
    })
  }
  return choices.filter(
    (f) => (target !== 'rest' || f.lag === 1) && (target !== 'stress' || f.id !== 'priorStress'),
  )
}
