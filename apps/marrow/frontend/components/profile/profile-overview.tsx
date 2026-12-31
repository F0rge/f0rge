'use client'

import Link from 'next/link'
import { ChevronDown } from 'lucide-react'
import { FetchError } from '@f0rge/ui'
import { useAccount, useConnections, useEntryStats, useGroups } from '@/lib/api/hooks'
import { MetricCards } from './metric-cards'

export function ProfileOverview() {
  const stats = useEntryStats()
  const account = useAccount().data
  const connections = useConnections().data
  const groups = useGroups().data
  const since = account?.created_at
    ? new Date(account.created_at).toLocaleDateString('en-GB', { month: 'long', year: 'numeric' })
    : null
  return (
    <aside className="personal-overview">
      <div className="flex flex-wrap gap-x-4 gap-y-1">
        <Link href="/people/connections">Connections {connections?.accepted.length}</Link>
        <Link href="/people/groups">Groups {groups?.filter((g) => g.my_status === 'joined').length}</Link>
        <Link href="/people/tags">Tagged meals</Link>
      </div>
      {stats.isError ? (
        <FetchError message="Could not load your activity." onRetry={() => stats.refetch()} />
      ) : stats.data && (
        <details>
          <summary>
            This week
            <span>{stats.data.week_days.filter(Boolean).length} of 7 days</span>
            <ChevronDown size={16} aria-hidden />
          </summary>
          <p className="mb-3 text-sm text-muted-foreground">
            <Link href="/history">{stats.data.total_checkins} check-ins</Link>
            {since && ` since ${since}`}
            {stats.data.current_streak_days > 0 && `, including a ${stats.data.current_streak_days}-day streak`}.
          </p>
          <MetricCards />
        </details>
      )}
    </aside>
  )
}
