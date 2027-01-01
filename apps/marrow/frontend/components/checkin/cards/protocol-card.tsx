'use client'

import Link from 'next/link'
import { Check, ChevronRight } from 'lucide-react'
import { Button, Card, CardContent, formatLocalDate } from '@f0rge/ui'
import { useProtocol, useLogDose } from '@/lib/api/hooks'
import { CheckinCardHeader } from '../checkin-card-header'
import type { CheckinCardCollapseProps } from '../checkin-card-collapse'

interface ProtocolCardProps extends CheckinCardCollapseProps {
  date: string
}

export function ProtocolCard({ date, collapsed, onToggleCollapsed }: ProtocolCardProps) {
  const { data: protocol } = useProtocol(date)
  const logDose = useLogDose(date)
  if (!protocol?.items.length) return null
  const { items, today, streak, best_streak } = protocol
  const current = formatLocalDate(new Date()) === date
  const progress = today.doses_planned
    ? today.doses_taken + ' of ' + today.doses_planned + ' doses'
    : undefined

  return (
    <Card>
      <CheckinCardHeader
        title={current ? 'Today’s protocol' : 'Treatment protocol'}
        progress={progress}
        collapsed={collapsed}
        onToggleCollapsed={onToggleCollapsed}
      />
      {!collapsed && (
        <CardContent className="daily-protocol">
          <ul>
            {items.map((item) => (
              <li key={item.id}>
                <div>
                  <span>{item.name}</span>
                  <p>
                    Day {item.day_num}
                    {item.dose && ' · ' + item.dose}
                  </p>
                </div>
                {item.doses_per_day ? (
                  <div role="group" aria-label={item.name + ' doses'}>
                    {Array.from({ length: item.doses_per_day }, (_, i) => {
                      const n = i + 1
                      const taken = n <= item.doses_taken
                      return (
                        <Button
                          key={n}
                          type="button"
                          variant="ghost"
                          aria-pressed={taken}
                          aria-label={'Dose ' + n + ' of ' + item.doses_per_day}
                          disabled={logDose.isPending}
                          onClick={() =>
                            logDose.mutate({ id: item.id, dosesTaken: n === item.doses_taken ? n - 1 : n })
                          }
                        >
                          {taken ? <Check /> : n}
                        </Button>
                      )
                    })}
                  </div>
                ) : (
                  <Link aria-label={'View treatments for ' + item.name} href="/treatments">
                    <ChevronRight size={17} />
                  </Link>
                )}
              </li>
            ))}
          </ul>
          <div className="protocol-footer">
            <Link href="/treatments">
              View all treatments
              <ChevronRight size={15} />
            </Link>
            {current && (streak > 0 || best_streak > 0) && (
              <span>
                {streak}-day streak · Best {best_streak}
              </span>
            )}
          </div>
        </CardContent>
      )}
    </Card>
  )
}
