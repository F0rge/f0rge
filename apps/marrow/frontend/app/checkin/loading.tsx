import { CheckinBoardSkeleton } from '@/components/checkin/checkin-board-skeleton'
import { PageShell } from '@/components/layout/page-shell'

export default function CheckinLoading() {
  return <PageShell className="daybook-page"><CheckinBoardSkeleton /></PageShell>
}
