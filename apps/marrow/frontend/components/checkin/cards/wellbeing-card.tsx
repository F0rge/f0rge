'use client'

import Link from 'next/link'
import { ArrowUpRight } from 'lucide-react'
import { Button, Card, CardContent } from '@f0rge/ui'
import { labels, legacyLabels } from '@/lib/checkin/week'
import { ScaleInput } from '../scale-input'
import { CheckinCardHeader } from '../checkin-card-header'
import type { CheckinCardCollapseProps } from '../checkin-card-collapse'

interface WellbeingCardProps extends CheckinCardCollapseProps {
  date: string
  overall: number | null
  onOverallChange: (v: number) => void
  sleepQuality: number | null
  onSleepQualityChange: (v: number) => void
  stress: number | null
  onStressChange: (v: number) => void
  fivePoint: boolean
  flare: boolean | null
  onFlareChange: (answer: boolean | null) => void
}

export function WellbeingCard({
  date,
  overall,
  onOverallChange,
  sleepQuality,
  onSleepQualityChange,
  stress,
  onStressChange,
  fivePoint,
  flare,
  onFlareChange,
  collapsed,
  onToggleCollapsed,
}: WellbeingCardProps) {
  const scales = fivePoint ? labels : legacyLabels
  const fields = [
    { id: 'overall', label: 'How was your day?', value: overall, change: onOverallChange },
    { id: 'sleep', label: 'Sleep quality (last night)', value: sleepQuality, change: onSleepQualityChange },
    { id: 'stress', label: 'Stress level', value: stress, change: onStressChange },
  ] as const
  const midpoint = fivePoint ? 3 : 2
  const question = flare
    ? 'What came before this flare?'
    : overall === midpoint
      ? 'Explore this day'
      : overall != null && overall < midpoint
        ? 'What came before this bad day?'
        : 'What came before this good day?'
  return (
    <Card>
      <CheckinCardHeader
        title="Wellbeing"
        tier="core"
        collapsed={collapsed}
        onToggleCollapsed={onToggleCollapsed}
      />
      {!collapsed && (
        <CardContent className="daily-fields">
          {fields.map(({ id, label, value, change }) => (
            <ScaleInput
              key={id}
              field={id}
              label={label}
              featured={id === 'overall'}
              value={value}
              onChange={(v) => change(Number(v))}
              options={scales[id].map((name, i) => ({ label: name, value: i + 1 }))}
            />
          ))}
          <div className="confirm-day" role="group" aria-labelledby="flare-question" data-field="flare">
            <span id="flare-question">Was this a flare day?</span>
            <div>
              {[false, true].map((answer) => (
                <Button
                  key={String(answer)}
                  variant="ghost"
                  aria-pressed={flare === answer}
                  onClick={() => onFlareChange(flare === answer ? null : answer)}
                >
                  {answer ? 'Yes' : 'No'}
                </Button>
              ))}
            </div>
          </div>
          {(overall !== null || flare) && (
            <Link href={'/signals?tab=day&date=' + date} className="day-context-link">
              {question}
              <ArrowUpRight size={15} aria-hidden />
            </Link>
          )}
        </CardContent>
      )}
    </Card>
  )
}
