'use client'

import Link from 'next/link'
import { useMemo, useSyncExternalStore } from 'react'
import { ChevronRight } from 'lucide-react'
import { toast } from 'sonner'
import { FetchError, formatDisplayDate } from '@f0rge/ui'
import { useAccount, useLabs, useMarkerCatalog } from '@/lib/api/hooks'
import { Spark } from './lab-chart'
import { markerHistory, resultText } from './lab-data'

const change = 'marrow:marker-pins'

function subscribe(callback: () => void) {
  window.addEventListener(change, callback)
  window.addEventListener('storage', callback)
  return () => {
    window.removeEventListener(change, callback)
    window.removeEventListener('storage', callback)
  }
}

function read(key?: string) {
  try {
    return key ? window.localStorage.getItem(key) : null
  } catch {
    return null
  }
}

/** Pins live on this device. Never attribute old, unscoped browser data to the signed-in person. */
export function usePinnedMarkers() {
  const { data } = useAccount()
  const key = data?.user_id && 'labs.pinnedMarkers.' + data.user_id
  const raw = useSyncExternalStore(subscribe, () => read(key), () => null)
  const pinned = useMemo<string[]>(() => {
    try {
      const ids: unknown = JSON.parse(raw ?? '[]')
      return Array.isArray(ids) ? [...new Set(ids.filter(id => typeof id === 'string' && /^[1-9]\d*$/.test(id)))] : []
    } catch { return [] }
  }, [raw])

  function toggle(id: string) {
    if (!key) return toast.error('Wait for your account to load and try again.')
    const next = pinned.includes(id) ? pinned.filter(n => n !== id) : [...pinned, id]
    try {
      window.localStorage.setItem(key, JSON.stringify(next))
      window.dispatchEvent(new Event(change))
    } catch {
      toast.error('Pins could not be saved in this browser.')
    }
  }
  return { pinned, toggle }
}

function PinList({ ids }: { ids: string[] }) {
  const { data, isLoading, isError, refetch } = useLabs()
  const catalog = useMarkerCatalog()
  if (isLoading) return <p role="status">Loading results…</p>
  if (isError) return <FetchError message="Could not load pinned results." onRetry={() => refetch()} />
  const history = markerHistory(data ?? [])
  return ids.map(id => {
    const rows = history.get(id)
    const latest = rows?.find(item => !item.review)
    return <Link key={id} href={'/labs?recView=markers&recId=' + id}
      className="flex min-h-14 items-center justify-between gap-4 border-b border-border py-3 hover:text-[var(--blue)]">
      <span className="min-w-0 break-words">{rows?.[0]?.reading.display_name ??
        catalog.data?.find(marker => String(marker.id) === id)?.display_name ?? 'Marker unavailable'}
        {latest && <small className="block text-sm text-muted-foreground">{formatDisplayDate(latest.date)}</small>}
      </span>
      <span className="ml-auto text-right">{latest ? resultText(latest.reading) : 'No reviewed results'}</span>
      {rows && latest && latest.reading.value != null &&
        <span className="hidden w-20 shrink-0 sm:block"><Spark points={rows} unit={latest.reading.unit ?? ''} /></span>}
      <ChevronRight className="shrink-0" size={16} aria-hidden />
    </Link>
  })
}

export function PinnedMarkers() {
  const { pinned } = usePinnedMarkers()
  return <section id="pinned-markers" tabIndex={-1} aria-labelledby="pinned-markers-title" className="mt-7 scroll-mt-24 border-t border-border pt-7 pb-5">
    <h3 id="pinned-markers-title" className="mb-3 text-xl font-medium">Pinned markers</h3>
    {pinned.length ? <PinList ids={pinned} /> : <Link className="underline underline-offset-4" href="/labs?recView=markers">
      Choose markers in Labs
    </Link>}
  </section>
}
