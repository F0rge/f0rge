'use client'

import { useRef, useState } from 'react'
import Link from 'next/link'
import { ChevronRight } from 'lucide-react'
import { Button, Card, CardContent, FetchError, nowHHMM } from '@f0rge/ui'
import { CheckinCardHeader } from '@/components/checkin/checkin-card-header'
import type { CheckinCardCollapseProps } from '@/components/checkin/checkin-card-collapse'
import { MedicationIntakeEditor } from '@/components/checkin/medication-quick-add-dialog'
import { useMedicationCatalog } from '@/lib/api/hooks'
import type { MedicationIntake } from '@/lib/api/types'
import styles from '../medication-intakes.module.css'

interface MedicationsCardProps extends CheckinCardCollapseProps {
  value: MedicationIntake[]
  onChange: (v: MedicationIntake[]) => void
}

interface Selection {
  initial: MedicationIntake
  index: number | null
}

export function MedicationsCard({ value, onChange, collapsed, onToggleCollapsed }: MedicationsCardProps) {
  const [selection, select] = useState<Selection | null>(null)
  const { data: catalog = [], isPending, isError, refetch } = useMedicationCatalog(true)
  const active = catalog.filter((c) => !c.archived)
  const label = (key: string) => catalog.find((c) => c.key === key)?.label ?? key
  const body = useRef<HTMLDivElement>(null)
  function close() {
    select(null)
    requestAnimationFrame(() => body.current?.focus({ preventScroll: true }))
  }
  function save(items: MedicationIntake[]) {
    onChange(items)
    close()
  }
  return (
    <Card className="h-full">
      <CheckinCardHeader title="Medications" tier="catalog" {...{ collapsed, onToggleCollapsed }} />
      {!collapsed && (
        <CardContent>
          <div ref={body} className={styles.intakes} tabIndex={-1} role="group" aria-label="Medications taken">
            {selection ? (
              <MedicationIntakeEditor {...selection} {...{ catalog, value, save, close }} />
            ) : (
              <>
                {value.length > 0 && (
                  <div>
                    {value.map((intake, index) => {
                      const time = intake.time || 'No time'
                      const details = [label(intake.key), intake.dose, intake.reason].filter(Boolean).join(', ')
                      return (
                        <Button
                          key={index}
                          type="button"
                          className={styles.row}
                          variant="ghost"
                          onClick={() => select({ initial: intake, index })}
                        >
                          <span>
                            <span className="sr-only">Edit </span>
                            {time}
                          </span>
                          <span>{details}</span>
                          <ChevronRight size={16} aria-hidden />
                        </Button>
                      )
                    })}
                  </div>
                )}
                {isPending ? (
                  <p role="status">Loading medications…</p>
                ) : isError ? (
                  <FetchError message="Couldn’t load your medications." onRetry={() => void refetch()} />
                ) : active.length ? (
                  <div className={styles.picker} role="group" aria-label="Record an intake">
                    {active.map((m) => (
                      <Button
                        variant="ghost"
                        type="button"
                        key={m.key}
                        onClick={() => select({ initial: { key: m.key, time: nowHHMM() }, index: null })}
                      >
                        {m.label}
                      </Button>
                    ))}
                  </div>
                ) : (
                  <Link className={styles.choose} href="/customize/catalogs?catalog=medications">
                    Choose medications
                  </Link>
                )}
              </>
            )}
          </div>
        </CardContent>
      )}
    </Card>
  )
}
