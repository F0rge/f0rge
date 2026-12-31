'use client'

import { useState, type ReactNode } from 'react'
import Link from 'next/link'
import { ArrowLeft } from 'lucide-react'
import { Button } from '@f0rge/ui'
import { toast } from 'sonner'
import { PageShell } from '@/components/layout/page-shell'
import { loadHiddenCards, saveHiddenCards, type CardId } from '@/lib/checkin/card-order'
import { customizeLinks, type CustomizePageId } from './customize-links'

const names = {
  food: 'Food & drinks',
  supplements: 'Supplements',
  medications: 'Medications',
  trackers: 'Trackers',
  symptoms: 'Symptoms',
} satisfies Partial<Record<CardId, string>>

type LinkedSection = keyof typeof names

/** Only mounted by the client-only editors for the corresponding daily section. */
function HiddenSection({ section }: { section: LinkedSection }) {
  const [hidden, setHidden] = useState(() => loadHiddenCards().includes(section))
  if (!hidden) return null
  return (
    <div className="mb-5 flex flex-wrap items-center justify-between gap-3 rounded-xl bg-muted p-4 text-sm">
      <p>{names[section]} is hidden from the daily check-in.</p>
      <Button
        type="button" variant="outline"
        onClick={() => {
          try {
            saveHiddenCards(loadHiddenCards().filter((id) => id !== section))
            setHidden(false)
          } catch (error) {
            if (!(error instanceof Error)) throw error
            toast.error('Could not save your preference on this device.')
          }
        }}
      >
        Show section
      </Button>
    </div>
  )
}

interface Props {
  page: CustomizePageId
  section?: LinkedSection
  actions?: ReactNode
  children: ReactNode
}

export function CustomizeDetail({ page, section, actions, children }: Props) {
  const title = customizeLinks.find(([id]) => id === page)?.[1]
  return (
    <PageShell className="customize-grid">
      <aside className="customize-intro">
        <Link href="/customize" className="customize-back">
          <ArrowLeft size={17} aria-hidden />Customize check-in
        </Link>
        <nav aria-label="Customize check-in">
          {customizeLinks.map(([id, label]) => (
            <Link key={id} href={`/customize/${id}`} aria-current={page === id ? 'page' : undefined}>
              {label}
            </Link>
          ))}
        </nav>
      </aside>
      <div className="customize-content">
        <div className="customize-heading">
          <h1>{title}</h1>
          {actions}
        </div>
        {section && <HiddenSection key={section} section={section} />}
        {children}
      </div>
    </PageShell>
  )
}
