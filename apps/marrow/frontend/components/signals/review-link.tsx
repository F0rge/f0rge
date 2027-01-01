'use client'
import { ArrowUpRight } from 'lucide-react'
import { useSyncExternalStore } from 'react'
import Link from 'next/link'
import { loadHiddenCards, type CardId } from '@/lib/checkin/card-order'
function subscribe(callback: () => void) {
  window.addEventListener('storage', callback)
  return () => window.removeEventListener('storage', callback)
}
export function useReviewHref(section: CardId | null, day: string, metric?: string) {
  const hidden = useSyncExternalStore(
    subscribe,
    () => !!section && loadHiddenCards().includes(section),
    () => false,
  )
  const params = new URLSearchParams()
  if (section) params.set('jump', section)
  if (metric) params.set('metric', metric)
  const href = hidden
    ? '/customize/reorder'
    : !section
      ? '/settings?panel=health'
      : '/checkin/' + day + '?' + params
  return { href, hidden }
}
export function ReviewLink({
  section,
  day,
  metric,
  children,
}: {
  section: CardId | null
  day: string
  metric?: string
  children: string
}) {
  const { href, hidden } = useReviewHref(section, day, metric)
  return (
    <Link className="soft-link" href={href}>
      {hidden ? 'Show section in Settings' : children}
      <ArrowUpRight size={16} />
    </Link>
  )
}
