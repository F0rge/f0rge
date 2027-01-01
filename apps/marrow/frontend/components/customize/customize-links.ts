export const customizeLinks = [
  ['reorder', 'Reorder & visibility', 'Choose which sections appear and in what order.'],
  ['defaults', 'Check-in defaults', 'Set starting values for supplements and symptoms.'],
  ['core-scales', 'Core scales', 'See how wellbeing and gut symptoms are measured.'],
  ['catalogs', 'Catalogs', 'Choose supplements, medications and diet tags.'],
  ['ingredients', 'Dietary ingredients', 'Match foods and aliases to meal tags.'],
  ['trackers', 'Custom trackers', 'Count daily habits or answer yes or no.'],
  ['symptoms', 'Custom symptoms', 'Choose symptoms to rate from 0 to 10.'],
] as const

export type CustomizePageId = typeof customizeLinks[number][0]
