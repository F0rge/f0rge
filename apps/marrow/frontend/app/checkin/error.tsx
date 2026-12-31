'use client'

import { FetchError } from '@f0rge/ui'
import { PageShell } from '@/components/layout/page-shell'

export default function CheckinError({ reset }: { reset: () => void }) {
  return (
    <PageShell>
      <h1 className="page-heading">Daily check-in</h1>
      <FetchError message="Couldn’t load your check-in." onRetry={reset} />
    </PageShell>
  )
}
