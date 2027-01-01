import Link from 'next/link'
import { BookOpen, CalendarDays, ChartNoAxesCombined, FlaskConical, Pill, Settings } from 'lucide-react'
import { UserAvatar } from '@/components/account/user-avatar'
import { MarrowWordmark } from '@/components/brand/marrow-wordmark'

const tabs = [
  { href: '/checkin', title: 'Today', Icon: BookOpen },
  { href: '/history', title: 'History', Icon: CalendarDays },
  { href: '/signals', title: 'Signals', Icon: ChartNoAxesCombined },
  { href: '/treatments', title: 'Treatments', Icon: Pill },
  { href: '/labs', title: 'Labs', Icon: FlaskConical },
]

export function MainNavigation({ pathname, keyboardOpen }: { pathname: string; keyboardOpen: boolean }) {
  const journalDate = pathname.match(/^\/checkin\/(\d{4}-\d{2}-\d{2})$/)?.[1]
  function target(href: string) {
    if (journalDate && href === '/history') return href + '?date=' + journalDate
    if (journalDate && href === '/signals') return href + '?tab=day&date=' + journalDate
    return href
  }
  const inSettings = /^\/(settings|customize|people|account)(\/|$)/.test(pathname)
  return (
    <header className="daybook-header">
      <Link href="/checkin" className="brand-link" aria-label="Marrow home">
        <MarrowWordmark />
      </Link>
      <nav
        aria-label="Primary"
        className="daybook-tabs"
        data-tour="bottom-nav"
        data-keyboard={keyboardOpen || undefined}
      >
        {tabs.map(({ href, title, Icon }) => {
          const selected =
            pathname.startsWith(href) ||
            (href === '/signals' && ['/insights', '/hypotheses'].includes(pathname))
          return (
            <Link key={href} href={target(href)} aria-current={selected ? 'page' : undefined}>
              <Icon size={19} aria-hidden />
              {title}
            </Link>
          )
        })}
      </nav>
      <div className="daybook-tools">
        <Link href="/settings" aria-label="Settings" aria-current={inSettings ? 'page' : undefined}>
          <Settings size={19} aria-hidden />
          <span>Settings</span>
        </Link>
        <Link
          href="/profile"
          data-tour="profile-tab"
          aria-label="Profile"
          aria-current={pathname === '/profile' ? 'page' : undefined}
        >
          <UserAvatar size="sm" />
        </Link>
      </div>
    </header>
  )
}
