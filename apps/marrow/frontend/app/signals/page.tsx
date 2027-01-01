import { Suspense } from 'react'
import { PageShell } from '@/components/layout/page-shell'
import { SignalsLoading } from '@/components/signals/signal-controls'
import { SignalsHome } from '@/components/signals/signals-home'
import './ink.css'
import './patterns.css'
import './day-evidence.css'
import './trends.css'

export default function SignalsPage() {
  return (
    <PageShell className="signals-shell">
      <Suspense fallback={<SignalsLoading />}>
        <SignalsHome />
      </Suspense>
    </PageShell>
  )
}
