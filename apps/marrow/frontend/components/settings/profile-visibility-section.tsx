'use client'

import { toast } from 'sonner'
import { Button, FetchError } from '@f0rge/ui'
import { Check } from 'lucide-react'
import { ProfileMeals } from './hidden-meals-section'
import { handleMutationError } from '@f0rge/ui/api'
import { ScaleInput } from '@/components/checkin/scale-input'
import { useDietTagCatalog } from '@/lib/api/hooks/catalogs'
import { useUpdateProfileTagFilter, useUserSettings } from '@/lib/api/hooks/settings'
import type { ProfileTagFilterMode } from '@/lib/api/types/settings'
import { SettingsNext, SettingsSection } from './settings-section'

const MODE_OPTIONS = [
  { value: 'off' as const, label: 'Off' },
  { value: 'hide' as const, label: 'Hide' },
  { value: 'show_only' as const, label: 'Show only' },
]

export function ProfileVisibilitySection() {
  const settings = useUserSettings()
  const catalog = useDietTagCatalog(true)
  const updateFilter = useUpdateProfileTagFilter()

  if (settings.isError || catalog.isError) {
    return <FetchError message="Could not load visibility settings." onRetry={() => {
      void settings.refetch()
      void catalog.refetch()
    }} />
  }
  if (!settings.data || !catalog.data) return <div className="h-52 animate-pulse rounded-xl bg-muted" />

  const draft = updateFilter.isPending ? updateFilter.variables : settings.data
  const mode = draft.profile_tag_filter_mode
  const selected = draft.profile_filter_tags
  const tags = catalog.data.filter((tag) => !tag.archived || selected.includes(tag.key))
  const archived = tags.filter((tag) => tag.archived)

  const persist = async (nextMode: ProfileTagFilterMode, nextTags: string[]) => {
    try {
      await updateFilter.mutateAsync({
        profile_tag_filter_mode: nextMode,
        profile_filter_tags: nextTags,
      })
      toast.success('Profile visibility saved')
    } catch (err) {
      handleMutationError(err, 'Could not save profile visibility')
    }
  }

  const handleModeChange = (value: number | string) => {
    const next = value as ProfileTagFilterMode
    if (next === mode || updateFilter.isPending) return
    void persist(next, selected)
  }

  const toggleTag = (key: string) => {
    const next = selected.includes(key)
      ? selected.filter((k) => k !== key)
      : [...selected, key]
    void persist(mode, next)
  }

  return (
    <>
      <SettingsSection>
        <p>Filter meals on your profile by diet tag. Your check-ins keep every meal.</p>
        <ScaleInput label="Rule" options={MODE_OPTIONS} value={mode} onChange={handleModeChange} />
        {mode !== 'off' && (tags.length ? (
          <div className="profile-tags flex flex-wrap gap-2" role="group" aria-label="Diet tags">
            {tags.map((tag) => (
              <Button
                variant="ghost"
                key={tag.key}
                type="button"
                aria-pressed={selected.includes(tag.key)}
                onClick={() => toggleTag(tag.key)}
                disabled={updateFilter.isPending}
              >
                <Check size={15} aria-hidden />{tag.label}
              </Button>
            ))}
          </div>
        ) : <SettingsNext href="/customize/catalogs?catalog=dietTags">Choose tags in Customize</SettingsNext>)}
        {mode !== 'off' && !selected.length && (
          <p role="status" className="text-sm text-muted-foreground">
            Choose at least one tag to start filtering your meals.
          </p>
        )}
        {mode !== 'off' && archived.length > 0 && (
          <p className="text-sm text-muted-foreground">
            This rule still uses archived tags ({archived.map((tag) => tag.label).join(', ')}).
          </p>
        )}
      </SettingsSection>
      <SettingsSection title="Profile preview">
        <ProfileMeals />
        <SettingsNext href="/profile">View profile</SettingsNext>
        <SettingsNext href="/settings?panel=hidden">Hidden meals</SettingsNext>
      </SettingsSection>
    </>
  )
}
