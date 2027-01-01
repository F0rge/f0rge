/** One directory drives both the unfiltered settings page and its search results. */
export const settings = {
  account: ['Account', 'profile photo email handle display name password security delete export data csv'],
  customize: ['Customize', 'customise check-in cards order visibility symptoms trackers defaults scales catalog diet ingredients supplements'],
  hypotheses: ['Hypothesis scoreboard', 'hypotheses signals tests questions tracked patterns flare'],
  connections: ['Connections', 'requests tag meals people friends handles'],
  groups: ['Groups', 'organize invitations connections members'],
  tags: ['Tagged meals', 'approved pending shared incoming outgoing approve decline'],
  appearance: ['Appearance', 'light dark theme system texture colours colors motion animation reduce device display pixel'],
  onboarding: ['Onboarding', 'replay guided app tour help'],
  weather: ['Weather', 'Open-Meteo location snapshot fetch check-in'],
  health: ['Health data', 'import download csv template json wearable heart steps sleep HRV'],
  tokens: ['External access tokens', 'MCP Codex client access revoke create token configuration API'],
  ai: ['AI settings', 'OpenRouter chat analysis models embedding API key artificial intelligence photos'],
  delivery: ['Tagged meals defaults', 'approve delivery automatic manually tags'],
  visibility: ['Profile visibility', 'auto hide meals diet tags filter privacy'],
  hidden: ['Hidden meals', 'remove unhide profile restore'],
  sources: ['Data sources', 'weather catalog reference Open-Meteo'],
  logout: ['Log out', 'session sign out logout'],
} as const

export type Setting = keyof typeof settings

const routes = {
  account: '/account',
  customize: '/customize',
  hypotheses: '/hypotheses',
  connections: '/people/connections',
  groups: '/people/groups',
  tags: '/people/tags',
} as const

export type Panel = Exclude<Setting, keyof typeof routes>

type Group = { title: string; items: Setting[] }
const columns: Group[][] = [
  [
    { title: 'Your account', items: ['account', 'customize', 'hypotheses'] },
    { title: 'How you use Marrow', items: ['appearance', 'onboarding'] },
    { title: 'Integrations', items: ['weather', 'health', 'tokens'] },
    { title: 'AI', items: ['ai'] },
  ],
  [
    { title: 'Your connections', items: ['connections', 'groups', 'tags'] },
    { title: 'Social', items: ['delivery', 'visibility', 'hidden'] },
    { title: 'About', items: ['sources'] },
    { title: 'Session', items: ['logout'] },
  ],
]

export function searchSettings(query: string) {
  const words = query.toLowerCase().trim().split(/\s+/)
  return columns.map((groups) => groups.map(({ title, items }) => ({
    title,
    items: items.filter((id) => {
      const match = [title, ...settings[id]].join(' ').toLowerCase()
      return words.every((word) => match.includes(word))
    }),
  })).filter((group) => group.items.length > 0)).filter((groups) => groups.length > 0)
}

export function settingsUrl(query = '', id?: Setting) {
  if (id && Object.hasOwn(routes, id)) return routes[id as keyof typeof routes]
  const params = new URLSearchParams()
  if (id) params.set('panel', id)
  if (query) params.set('q', query)
  return params.size ? `/settings?${params}` : '/settings'
}

export function readPanel(value: string | null): Panel | null {
  return value && Object.hasOwn(settings, value) && !Object.hasOwn(routes, value)
    ? value as Panel
    : null
}
