import Link from 'next/link'
import { ArrowLeft } from 'lucide-react'
import { HubRow } from '@/components/customize/hub-row'
import { customizeLinks } from '@/components/customize/customize-links'
import { PageShell } from '@/components/layout/page-shell'

export const metadata = { title: 'Customize check-in' }

export default function CustomizePage() {
  return (
    <PageShell className="customize-grid customize-index">
      <aside className="customize-intro">
        <Link href="/settings" className="customize-back">
          <ArrowLeft size={17} aria-hidden />Settings
        </Link>
        <h1 data-tour="customize-hub">Customize <span className="whitespace-nowrap">check-in</span></h1>
      </aside>
      <nav className="customize-choices" aria-label="Check-in preferences">
        {customizeLinks.map(([id, title, description]) => (
          <HubRow key={id} href={`/customize/${id}`} title={title} description={description} />
        ))}
      </nav>
    </PageShell>
  )
}
