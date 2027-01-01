import type { ReactNode } from 'react'
import Link from 'next/link'
import { ChevronRight } from 'lucide-react'

interface SettingsSectionProps {
  title?: string
  id?: string
  children: ReactNode
}

export function SettingsSection({ title, id, children }: SettingsSectionProps) {
  return (
    <section className="settings-section" aria-labelledby={id}>
      {title && <h2 id={id} tabIndex={id ? -1 : undefined}>{title}</h2>}
      {children}
    </section>
  )
}

export function SettingsNext({ href, children }: { href: string; children: ReactNode }) {
  return (
    <Link href={href} className="settings-next">
      {children}<ChevronRight size={17} aria-hidden />
    </Link>
  )
}
