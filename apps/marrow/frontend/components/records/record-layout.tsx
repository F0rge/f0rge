import type { ReactNode } from 'react'
import { ArrowLeft } from 'lucide-react'
import { Button } from '@f0rge/ui'
import './records.css'

interface HeadingProps {
  title: 'Treatments' | 'Labs'
  views: readonly (readonly [string, string])[]
  selected: string
  onChange: (id: string) => void
  children: ReactNode
}

export function RecordHeader({ title, views, selected, onChange, children }: HeadingProps) {
  return <>
    <div className="rec-title" data-tour={title === 'Labs' ? 'labs-page' : 'treatments-page'}>
      <h1>{title}</h1>
      <div className="rec-actions">{children}</div>
    </div>
    <div className="rec-views" role="group" aria-label={title === 'Labs' ? 'Group results' : 'Treatment status'}>
      {views.map(([key, label]) => (
        <Button key={key} type="button" variant="ghost" aria-pressed={selected === key} onClick={() => onChange(key)}>
          {label}
        </Button>
      ))}
    </div>
  </>
}

interface LayoutProps {
  open: boolean
  index: ReactNode
  back: () => void
  backLabel: string
  children: ReactNode
}

export function RecordLayout({ open, index, backLabel, back, children }: LayoutProps) {
  return (
    <div className="rec-layout" data-open={open}>
      <div className="rec-index">{index}</div>
      {children && <section className="rec-detail">
        <Button variant="ghost" type="button" className="rec-back" onClick={back}>
          <ArrowLeft size={16} />{backLabel}
        </Button>
        {children}
      </section>}
    </div>
  )
}
