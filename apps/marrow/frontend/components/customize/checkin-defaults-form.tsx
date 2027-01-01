'use client'

import Link from 'next/link'
import { Button } from '@f0rge/ui'
import { Loader2 } from 'lucide-react'
import type { SupplementCatalogItem, SymptomCatalogItem } from '@/lib/api/types'

const SEVERITY_VALUES = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]

interface CheckinDefaultsFormProps {
  supplements: SupplementCatalogItem[]
  symptoms: SymptomCatalogItem[]
  supplementsLoading: boolean
  symptomsLoading: boolean
  selectedSupplements: string[]
  onSupplementsChange: (keys: string[]) => void
  symptomDefaults: Record<string, number>
  onSymptomDefaultsChange: (value: Record<string, number>) => void
}

export function CheckinDefaultsForm({
  supplements,
  symptoms,
  supplementsLoading,
  symptomsLoading,
  selectedSupplements,
  onSupplementsChange,
  symptomDefaults,
  onSymptomDefaultsChange,
}: CheckinDefaultsFormProps) {
  const selectedSuppSet = new Set(selectedSupplements)

  const toggleSupplement = (key: string) => {
    const next = selectedSuppSet.has(key)
      ? selectedSupplements.filter((k) => k !== key)
      : [...selectedSupplements, key]
    onSupplementsChange(next)
  }

  const toggleSymptom = (key: string) => {
    if (key in symptomDefaults) {
      const next = { ...symptomDefaults }
      delete next[key]
      onSymptomDefaultsChange(next)
    } else {
      onSymptomDefaultsChange({ ...symptomDefaults, [key]: 5 })
    }
  }

  const setSeverity = (key: string, severity: number) => {
    onSymptomDefaultsChange({ ...symptomDefaults, [key]: severity })
  }

  return (
    <div className="space-y-8">
      <section>
        <div className="mb-3 flex items-center justify-between">
          <h2 className="text-sm font-semibold">Supplements</h2>
          {!supplementsLoading && supplements.length > 0 && (
            <div className="flex gap-3 text-xs">
              <Button variant="ghost"
                type="button"
                onClick={() => onSupplementsChange(supplements.map((s) => s.key))}
                className="text-muted-foreground underline"
              >
                All
              </Button>
              <Button variant="ghost"
                type="button"
                onClick={() => onSupplementsChange([])}
                className="text-muted-foreground underline"
              >
                None
              </Button>
            </div>
          )}
        </div>

        {supplementsLoading && (
          <div className="flex items-center justify-center py-4 text-muted-foreground">
            <Loader2 className="size-4 animate-spin" />
          </div>
        )}

        {!supplementsLoading && supplements.length === 0 && (
          <p className="text-sm text-muted-foreground">
            <Link className="underline" href="/customize/catalogs">Choose supplements</Link> before setting defaults.
          </p>
        )}

        {!supplementsLoading && supplements.length > 0 && (
          <>
            {selectedSupplements.length === 0 && (
              <p className="mb-2 text-sm text-muted-foreground">
                New days start with no supplements checked.
              </p>
            )}
            <div className="flex flex-wrap gap-2">
              {supplements.map((supp) => {
                const selected = selectedSuppSet.has(supp.key)
                return (
                  <Button variant="ghost"
                    key={supp.key}
                    type="button"
                    aria-pressed={selected}
                    onClick={() => toggleSupplement(supp.key)}
                    className={[
                      'min-h-11 rounded-full border px-4 py-2.5 text-sm font-medium transition-colors',
                      selected
                        ? 'border-primary bg-primary text-primary-foreground hover:bg-primary hover:text-primary-foreground'
                        : 'border-border bg-muted text-muted-foreground',
                    ].join(' ')}
                  >
                    {supp.label}
                  </Button>
                )
              })}
            </div>
          </>
        )}
      </section>

      <section>
        <h2 className="mb-3 text-sm font-semibold">Symptoms</h2>

        {symptomsLoading && (
          <div className="flex items-center justify-center py-4 text-muted-foreground">
            <Loader2 className="size-4 animate-spin" />
          </div>
        )}

        {!symptomsLoading && symptoms.length === 0 && (
          <p className="text-sm text-muted-foreground">
            <Link className="underline" href="/customize/symptoms">Add a symptom</Link> before setting its default.
          </p>
        )}

        {!symptomsLoading && symptoms.length > 0 && (
          <div className="space-y-2">
            {symptoms.map((symptom) => {
              const selected = symptom.key in symptomDefaults
              const severity = symptomDefaults[symptom.key]
              return (
                <div key={symptom.key}>
                  <Button variant="ghost"
                    type="button"
                    aria-pressed={selected}
                    onClick={() => toggleSymptom(symptom.key)}
                    className={`min-h-[48px] w-full rounded-xl border px-3 py-2.5 text-left text-sm font-medium transition-colors ${
                      selected
                        ? 'border-primary bg-primary text-primary-foreground hover:bg-primary hover:text-primary-foreground'
                        : 'border-border bg-muted text-muted-foreground'
                    }`}
                  >
                    {symptom.label}
                    {selected && (
                      <span className="ml-2 text-primary-foreground/70">
                        {severity}/10
                      </span>
                    )}
                  </Button>

                  {selected && (
                    <div className="mt-1.5 px-0.5 pb-1">
                      <div className="flex flex-wrap gap-1">
                        {SEVERITY_VALUES.map((v) => (
                          <Button variant="ghost"
                            key={v}
                            type="button"
                            aria-label={`${symptom.label} severity ${v}`}
                            aria-pressed={severity === v}
                            onClick={() => setSeverity(symptom.key, v)}
                            className={`min-h-11 min-w-10 flex-shrink-0 rounded-lg border text-xs font-semibold transition-colors ${
                              severity === v
                                ? 'border-primary bg-primary text-primary-foreground hover:bg-primary hover:text-primary-foreground'
                                : 'border-border bg-muted text-muted-foreground'
                            }`}
                          >
                            {v}
                          </Button>
                        ))}
                      </div>
                    </div>
                  )}
                </div>
              )
            })}
          </div>
        )}
      </section>
    </div>
  )
}
