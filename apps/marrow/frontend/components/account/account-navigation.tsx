'use client'

import { useEffect, useRef, useState } from 'react'
import { ChevronDown } from 'lucide-react'
import { Button } from '@f0rge/ui'

const sections = [
  ['profile', 'Profile'],
  ['password', 'Password'],
  ['export', 'Export data'],
  ['session', 'Session'],
  ['deletion', 'Delete account'],
] as const

export function AccountNavigation() {
  const [open, setOpen] = useState(false)
  const menu = useRef<HTMLElement>(null)
  const toggle = useRef<HTMLButtonElement>(null)

  useEffect(() => {
    if (!open) return
    const dismiss = (event: Event) => {
      if (!menu.current?.contains(event.target as Node)) setOpen(false)
    }
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setOpen(false)
        toggle.current?.focus()
      }
    }
    document.addEventListener('keydown', escape)
    document.addEventListener('pointerdown', dismiss)
    document.addEventListener('focusin', dismiss)
    return () => {
      document.removeEventListener('keydown', escape)
      document.removeEventListener('pointerdown', dismiss)
      document.removeEventListener('focusin', dismiss)
    }
  }, [open])

  return (
    <nav className="account-navigation" aria-label="Account sections" ref={menu}>
      <Button
        type="button"
        ref={toggle}
        variant="secondary"
        aria-expanded={open}
        aria-controls="account-sections"
        onClick={() => setOpen(!open)}
      >
        Sections <ChevronDown size={16} aria-hidden />
      </Button>
      <div id="account-sections" data-open={open}>
        {sections.map(([key, title]) => (
          <a key={key} href={`#account-${key}`} onClick={() => setOpen(false)}>{title}</a>
        ))}
      </div>
    </nav>
  )
}
