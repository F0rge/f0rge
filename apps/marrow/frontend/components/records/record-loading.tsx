import { PageShell } from '@/components/layout/page-shell'

export function RecordLoading({ title }: { title: string }) {
  return (
    <PageShell>
      <h1>{title}</h1>
      <RecordSkeleton />
    </PageShell>
  )
}

export function RecordSkeleton() {
  return (
    <div role="status" aria-label="Loading records" className="mt-5 grid gap-6 motion-safe:animate-pulse md:grid-cols-[1fr_1.5fr]">
      <div className="grid gap-3">
        {[1, 2, 3].map(id => <div key={id} className="h-16 rounded-xl bg-muted" />)}
      </div>
      <div className="hidden rounded-2xl bg-muted md:block" />
    </div>
  )
}
