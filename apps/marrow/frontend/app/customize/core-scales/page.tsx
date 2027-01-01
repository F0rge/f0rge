import Link from 'next/link'
import { labels, legacyLabels } from '@/lib/checkin/week'
import { CustomizeDetail } from '@/components/customize/customize-detail'
import { TierBanner } from '@/components/customize/tier-banner'

export const metadata = { title: 'Core scales' }

const wellbeing = [
  ['How was your day?', labels.overall.join(', ')],
  ['Sleep quality (last night)', labels.sleep.join(', ')],
  ['Stress level', labels.stress.join(', ')],
]
const gut = [
  ['Bloating', labels.bloating.join(', ')],
  ['Stool', 'Normal, Abnormal, Skipped'],
  ['Bristol type', 'Types 1–7 when stool is abnormal'],
  ['Completeness', 'Complete, Incomplete unless skipped'],
]
const previous = [
  ['How was your day?', legacyLabels.overall.join(', ')],
  ['Sleep quality (last night)', legacyLabels.sleep.join(', ')],
  ['Stress level', legacyLabels.stress.join(', ')],
]

function Scales({ title, scales }: { title: string; scales: string[][] }) {
  return (
    <section className="mt-6 border-t border-border pt-5">
      <h2>{title}</h2>
      <dl className="divide-y divide-border">
        {scales.map(([label, values]) => (
          <div className="flex flex-wrap justify-between gap-x-4 gap-y-1 py-3 text-sm" key={label}>
            <dt className="font-medium">{label}</dt>
            <dd className="text-muted-foreground">{values}</dd>
          </div>
        ))}
      </dl>
    </section>
  )
}

export default function CoreScalesPage() {
  return (
    <CustomizeDetail page="core-scales">
      <TierBanner tier="core">
        These scales stay fixed so you can compare entries over time. You can hide an entire section in{' '}
        <Link href="/customize/reorder" className="underline underline-offset-2">Reorder &amp; visibility</Link>.
      </TierBanner>
      <Scales title="Wellbeing" scales={wellbeing} />
      <Scales title="Gut" scales={gut} />
      <details className="mt-6 border-t border-border pt-5">
        <summary className="cursor-pointer font-medium">Earlier entries with three choices</summary>
        <Scales title="Original wellbeing scales" scales={previous} />
      </details>
    </CustomizeDetail>
  )
}
