'use client'

import { usePathname } from 'next/navigation'
import { useKeyboardOpen } from '@/hooks/use-keyboard-open'
import { MainNavigation } from './main-navigation'
import { DaybookPreferences } from './daybook-preferences'

export function AppShell({ children }: { children: React.ReactNode }) {
  const pathname = usePathname()
  const keyboardOpen = useKeyboardOpen()
  const publicPage = pathname === '/login' || pathname === '/signup'
  return (
    <DaybookPreferences>
      <a className="daybook-skip" href="#content">Skip to content</a>
      {!publicPage && <MainNavigation pathname={pathname} keyboardOpen={keyboardOpen} />}
      <main id="content" className="flex min-w-0 flex-1 flex-col" tabIndex={-1}>
        {children}
      </main>
    </DaybookPreferences>
  )
}
