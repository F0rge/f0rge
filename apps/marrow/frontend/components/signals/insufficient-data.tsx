import Link from 'next/link'
import type { SignalsMeta } from '@/lib/api/types/signals'

export function InsufficientDataBanner({ meta }: { meta: SignalsMeta }) {
  if (!meta.insufficient_data) return null
  return (
    <div role="status" data-tour="signals-insufficient" className="advanced-early">
      <p>
        Early counts are available in <Link href="/signals">Patterns</Link>. This report needs more check-ins.
      </p>
      <p>
        {meta.insufficient_reason ??
          'The model can use ' + meta.days_usable + ' of ' + meta.days_total + ' days in this period.'}
      </p>
      <Link href="/checkin" className="soft-link">
        Log a check-in
      </Link>
    </div>
  )
}
