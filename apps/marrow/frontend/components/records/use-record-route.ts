'use client'

import { useLayoutEffect, useRef } from 'react'
import { useSearchParams } from 'next/navigation'

type Patch = Partial<Record<'recView' | 'recId' | 'recForm' | 'recMore' | 'recFrom' | 'recReadings' | 'recStart', string | null>>

/** Use Next's native History integration for local navigation within a record collection. */
export function useRecordRoute() {
  const params = useSearchParams()
  const key = [params.get('recView'), params.get('recId'), params.get('recForm')].join(':')
  const last = useRef(key)
  useLayoutEffect(() => {
    if (key === last.current) return
    last.current = key
    if (document.activeElement?.matches('input[type=search]')) return
    const target = document.querySelector<HTMLElement>(
      params.has('recForm') ? '.rec-page h1' :
        params.has('recId') ? '.rec-detail h2' : '.rec-views [aria-pressed=true]',
    )
    if (!target) return
    target.focus({ preventScroll: true })
    if (params.has('recForm') || window.innerWidth < 781) {
      window.scrollTo(0, 0)
    } else if (target.getBoundingClientRect().top < 0) {
      target.scrollIntoView({ block: 'center' })
    }
  }, [key, params])

  function navigate(changes: Patch, replace = false) {
    const next = new URLSearchParams(window.location.search)
    for (const [field, value] of Object.entries(changes)) {
      if (value == null) next.delete(field)
      else next.set(field, value)
    }
    const url = window.location.pathname + (next.size ? '?' + next.toString() : '')
    if (replace) window.history.replaceState(null, '', url)
    else window.history.pushState(null, '', url)
  }

  return {
    id: params.get('recId'), view: params.get('recView'), form: params.get('recForm'),
    expanded: params.get('recMore') === 'yes', fromTimeline: params.get('recFrom') === 'timeline',
    allReadings: params.get('recReadings') === 'yes', start: params.get('recStart'), navigate,
  }
}
