import { Suspense } from 'react'
import { Journal } from '@/components/checkin/journal'
import CheckinLoading from './loading'

export default function CheckinPage() {
  return <Suspense fallback={<CheckinLoading />}><Journal /></Suspense>
}
