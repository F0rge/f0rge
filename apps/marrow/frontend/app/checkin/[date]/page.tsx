import { Journal } from '@/components/checkin/journal'

export default async function CheckinDatePage({ params }: { params: Promise<{ date: string }> }) {
  const { date } = await params
  return <Journal date={date} />
}
