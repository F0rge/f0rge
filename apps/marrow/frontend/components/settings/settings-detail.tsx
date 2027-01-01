import type { ReactNode } from 'react'
import Link from 'next/link'
import { ArrowLeft } from 'lucide-react'
import { PageShell } from '@/components/layout/page-shell'
import './settings-detail.css'

interface DetailProps {
  title: string
  back?: string
  backLabel?: string
  sidebar?: ReactNode
  children: ReactNode
}

export function SettingsDetail({
  title,
  back = '/settings',
  backLabel = 'Back to settings',
  sidebar,
  children,
}: DetailProps) {
  return (
    <PageShell className="settings-detail">
      <Link href={back} className="settings-back"><ArrowLeft size={17} aria-hidden />{backLabel}</Link>
      <div className="settings-split">
        <div className="settings-heading">
          <h1 tabIndex={-1}>{title}</h1>
          {sidebar}
        </div>
        <div className="settings-body">{children}</div>
      </div>
    </PageShell>
  )
}
