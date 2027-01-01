'use client'

import { toast } from 'sonner'
import { FetchError } from '@f0rge/ui'
import { ScaleInput } from '@/components/checkin/scale-input'
import { useUpdateTaggedMealMode, useUserSettings } from '@/lib/api/hooks/settings'
import { handleMutationError } from '@f0rge/ui/api'
import type { TaggedMealMode } from '@/lib/api/types/settings'
import { SettingsNext, SettingsSection } from './settings-section'

const MODE_OPTIONS = [
  { value: 'approve' as const, label: 'Approve' },
  { value: 'auto' as const, label: 'Auto' },
]

export function TaggedMealsSection() {
  const settings = useUserSettings()
  const updateMode = useUpdateTaggedMealMode()

  if (settings.isError) return <FetchError message="Could not load your preference." onRetry={() => settings.refetch()} />
  if (!settings.data) return <div className="h-32 animate-pulse rounded-xl bg-muted" />
  const mode = updateMode.isPending ? updateMode.variables.tagged_meal_mode : settings.data.tagged_meal_mode

  const handleChange = async (value: number | string) => {
    const next = value as TaggedMealMode
    if (next === mode || updateMode.isPending) return
    try {
      await updateMode.mutateAsync({ tagged_meal_mode: next })
      toast.success('Tagged meal preference saved')
    } catch (err) {
      handleMutationError(err, 'Could not save preference')
    }
  }

  return (
    <SettingsSection>
      <p>Choose what happens when someone tags you in a meal.</p>
      <ScaleInput label="Delivery" options={MODE_OPTIONS} value={mode} onChange={handleChange} />
      <p className="text-sm text-muted-foreground" role="status">
        {mode === 'approve'
          ? 'Review each tagged meal before it appears on your timeline.'
          : 'Add meals automatically once their analysis is confirmed.'}
      </p>
      <SettingsNext href="/people/tags">Review tagged meals</SettingsNext>
    </SettingsSection>
  )
}
