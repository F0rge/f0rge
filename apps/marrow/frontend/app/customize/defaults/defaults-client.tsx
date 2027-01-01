'use client'

import { useState, useMemo } from 'react'
import { toast } from 'sonner'
import { Button, FetchError } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { CheckinDefaultsForm } from '@/components/customize/checkin-defaults-form'
import { CustomizeDetail } from '@/components/customize/customize-detail'
import {
  useUserSettings,
  useUpdateCheckinDefaults,
  useSupplementCatalog,
  useSymptomCatalog,
} from '@/lib/api/hooks'

export default function DefaultsClient() {
  const settings = useUserSettings()
  const updateDefaults = useUpdateCheckinDefaults()
  const supplements = useSupplementCatalog(false)
  const { data: allSupplements = [], isLoading: supplementsLoading } = supplements
  const symptoms = useSymptomCatalog(false)
  const { data: allSymptoms = [], isLoading: symptomsLoading } = symptoms

  const activeSupplements = useMemo(
    () => allSupplements.filter((s) => !s.archived),
    [allSupplements],
  )
  const activeSymptoms = useMemo(
    () => allSymptoms.filter((s) => !s.archived),
    [allSymptoms],
  )
  const activeSuppKeys = useMemo(
    () => new Set(activeSupplements.map((s) => s.key)),
    [activeSupplements],
  )
  const activeSymptomKeys = useMemo(
    () => new Set(activeSymptoms.map((s) => s.key)),
    [activeSymptoms],
  )

  const serverSupplements = useMemo(() => {
    if (!settings.data || supplementsLoading) return null
    return (settings.data.default_supplements ?? []).filter((k) => activeSuppKeys.has(k))
  }, [settings.data, supplementsLoading, activeSuppKeys])

  const serverSymptoms = useMemo(() => {
    if (!settings.data || symptomsLoading) return null
    return Object.fromEntries(
      Object.entries(settings.data.default_symptoms ?? {}).filter(([k]) =>
        activeSymptomKeys.has(k),
      ),
    )
  }, [settings.data, symptomsLoading, activeSymptomKeys])

  const [localSupplements, setLocalSupplements] = useState<string[] | null>(null)
  const [localSymptoms, setLocalSymptoms] = useState<Record<string, number> | null>(null)

  const selectedSupplements = localSupplements ?? serverSupplements
  const symptomDefaults = localSymptoms ?? serverSymptoms

  const handleSave = async () => {
    if (selectedSupplements === null || symptomDefaults === null) return
    const payload = {
      default_supplements: selectedSupplements.filter((k) => activeSuppKeys.has(k)),
      default_symptoms: Object.fromEntries(
        Object.entries(symptomDefaults).filter(([k]) => activeSymptomKeys.has(k)),
      ),
    }
    try {
      await updateDefaults.mutateAsync(payload)
      setLocalSupplements(null)
      setLocalSymptoms(null)
      toast.success('Check-in defaults saved')
    } catch (err) {
      handleMutationError(err, 'Could not save check-in defaults')
    }
  }

  if (settings.isError || supplements.isError || symptoms.isError) {
    return (
      <CustomizeDetail page="defaults">
        <FetchError message="Failed to load settings." onRetry={() => {
          void settings.refetch()
          void supplements.refetch()
          void symptoms.refetch()
        }} />
      </CustomizeDetail>
    )
  }

  const draftReady = selectedSupplements !== null && symptomDefaults !== null

  return (
    <CustomizeDetail page="defaults">

      <p className="mb-6 text-sm leading-relaxed text-muted-foreground">
        New check-ins start with these values. The day is saved when you make a change.
      </p>
      {draftReady ? (
        <>
          <CheckinDefaultsForm
            supplements={activeSupplements}
            symptoms={activeSymptoms}
            supplementsLoading={supplementsLoading}
            symptomsLoading={symptomsLoading}
            selectedSupplements={selectedSupplements}
            onSupplementsChange={setLocalSupplements}
            symptomDefaults={symptomDefaults}
            onSymptomDefaultsChange={setLocalSymptoms}
          />
          <div className="mt-8">
            <Button
              className="min-h-11 rounded-full px-6"
              onClick={() => void handleSave()}
              disabled={updateDefaults.isPending}
            >
              {updateDefaults.isPending ? 'Saving…' : 'Save defaults'}
            </Button>
          </div>
        </>
      ) : (
        <div className="space-y-4">
          <div className="h-5 w-28 animate-pulse rounded bg-muted" />
          <div className="grid grid-cols-3 gap-2">
            {Array.from({ length: 6 }).map((_, i) => (
              <div key={i} className="h-12 animate-pulse rounded-xl bg-muted" />
            ))}
          </div>
        </div>
      )}
    </CustomizeDetail>
  )
}
