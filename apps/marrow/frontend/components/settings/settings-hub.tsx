'use client'

import { useRef, useState, useSyncExternalStore } from 'react'
import Link from 'next/link'
import { ChevronRight, Search, X } from 'lucide-react'
import { useTheme } from 'next-themes'
import { Button, Input } from '@f0rge/ui'
import { useAccount, useConnections, useGroups, useMealTags, useUserSettings } from '@/lib/api/hooks'
import { searchSettings, settings, settingsUrl, type Setting } from './settings-index'

function useSummaries() {
  const { theme } = useTheme()
  const mounted = useSyncExternalStore(() => () => {}, () => true, () => false)
  const account = useAccount().data
  const prefs = useUserSettings().data
  const counts: Partial<Record<Setting, number>> = {
    connections: useConnections().data?.pending_incoming.length,
    groups: useGroups().data?.filter((g) => g.my_status === 'invited').length,
    tags: useMealTags().data?.incoming_pending.length,
  }
  const values: Partial<Record<Setting, string>> = {
    account: account?.display_name || account?.handle || '',
    customize: 'Check-in & trackers',
    appearance: mounted && theme ? theme.charAt(0).toUpperCase() + theme.slice(1) : '',
    onboarding: 'Replay tour',
    health: 'Import',
    ai: 'OpenRouter',
    delivery: prefs && (prefs.tagged_meal_mode === 'approve' ? 'Approve' : 'Auto'),
    visibility: prefs && ({ off: 'Off', hide: 'Hide', show_only: 'Show only' })[prefs.profile_tag_filter_mode],
  }
  return { counts, values }
}

export function SettingsHub({ initialQuery }: { initialQuery: string }) {
  const [query, setQuery] = useState(initialQuery)
  const input = useRef<HTMLInputElement>(null)
  const { counts, values } = useSummaries()
  const columns = searchSettings(query)
  function change(value: string) {
    setQuery(value)
    window.history.replaceState(null, '', settingsUrl(value))
  }
  function clear() {
    change('')
    input.current?.focus()
  }

  return (
    <>
      <div className="settings-title" data-tour="settings-page">
        <h1>Settings</h1>
        <div className="settings-search">
          <Search size={18} aria-hidden />
          <Input
            ref={input}
            type="search"
            autoComplete="off"
            placeholder="Search settings"
            aria-label="Search settings"
            value={query}
            onChange={(event) => change(event.currentTarget.value)}
            onKeyDown={(event) => { if (event.key === 'Escape') clear() }}
          />
          {query && (
            <Button type="button" variant="ghost" size="icon" aria-label="Clear search" onClick={clear}>
              <X size={17} />
            </Button>
          )}
        </div>
      </div>
      {columns.length ? (
        <div className="settings-columns">
          {columns.map((groups) => (
            <div className="settings-column" key={groups[0].title}>
              {groups.map(({ title, items }) => (
                <section key={title}>
                  <h2>{title}</h2>
                  {items.map((id) => (
                    <Link
                      id={`pref-${id}`}
                      key={id}
                      href={settingsUrl(query, id)}
                      className="settings-entry"
                      aria-labelledby={`pref-${id}-label`}
                      aria-describedby={`pref-${id}-summary`}
                    >
                      <span id={`pref-${id}-label`}>{settings[id][0]}</span>
                      <span id={`pref-${id}-summary`} className={counts[id] ? 'settings-pending' : 'settings-value'}>
                        {counts[id] ? `${counts[id]} pending` : values[id]}
                      </span>
                      <ChevronRight size={16} aria-hidden />
                    </Link>
                  ))}
                </section>
              ))}
            </div>
          ))}
        </div>
      ) : (
        <div className="space-y-5" role="status">
          <p>No settings match this search.</p>
          <Button type="button" variant="outline" onClick={clear}>Show all settings</Button>
        </div>
      )}
    </>
  )
}
