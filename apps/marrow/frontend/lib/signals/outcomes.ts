import type { SymptomCatalogItem } from '@/lib/api/types'
import type { Outcome } from './patterns'
export function outcomes(symptoms: SymptomCatalogItem[]): Outcome[] {
  return [
    {
      id: 'good',
      name: 'Good days',
      singular: 'a good day',
      rule: 'A good day means Good or Great, including Very Good on the earlier scale.',
      section: 'wellbeing',
      get: (e) => (e.overall === undefined ? undefined : e.overall >= 3),
    },
    {
      id: 'bad',
      name: 'Bad days',
      singular: 'a bad day',
      rule: 'A bad day means Poor or Awful, including Very Poor on the earlier scale.',
      section: 'wellbeing',
      get: (e) => (e.overall === undefined ? undefined : e.overall <= 1),
    },
    {
      id: 'onset',
      name: 'Flare starts',
      singular: 'a new flare',
      rule: 'A flare starts when a reported flare follows a flare-free day. Only dates after a confirmed flare-free day count.',
      section: 'wellbeing',
      get: (e, p) => (p.flare === false ? e.flare : undefined),
    },
    {
      id: 'flare',
      name: 'Flare days',
      singular: 'a flare day',
      rule: 'Every day marked Yes counts, including days in the same episode.',
      section: 'wellbeing',
      get: (e) => e.flare,
    },
    {
      id: 'bloat',
      name: 'Bloating',
      singular: 'moderate or severe bloating',
      rule: 'Bloating counts when rated Moderate or Severe.',
      section: 'gut',
      get: (e) => (e.bloating === undefined ? undefined : e.bloating >= 2),
    },
    {
      id: 'sick',
      name: 'Sick days',
      singular: 'a sick day',
      rule: 'A sick day means a check-in marked as sick. Unmarked check-ins count in the other group.',
      section: 'trackers',
      get: (e) => e.sick,
    },
    {
      id: 'stress',
      name: 'High stress',
      singular: 'high stress',
      rule: 'High stress includes High and Severe ratings.',
      section: 'wellbeing',
      get: (e) => (e.stress === undefined ? undefined : e.stress >= 3),
    },
    {
      id: 'rest',
      name: 'Poor sleep',
      singular: 'poor sleep',
      rule: 'Poor sleep includes Poor and Awful ratings.',
      section: 'wellbeing',
      get: (e) => (e.sleep === undefined ? undefined : e.sleep <= 1),
    },
    ...symptoms
      .filter((s) => !s.archived)
      .map(
        ({ key, label }): Outcome => ({
          id: 'sym-' + key,
          name: label,
          section: 'symptoms',
          singular: label.toLowerCase() + ' at 5 or above',
          rule: label + ' counts at 5 or above on the 0–10 scale for this comparison.',
          get: (e) => (typeof e.symptoms?.[key] === 'number' ? e.symptoms[key] >= 5 : undefined),
        }),
      ),
  ]
}
