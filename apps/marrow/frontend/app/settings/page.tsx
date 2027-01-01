'use client'

import { Suspense } from 'react'
import { useSearchParams } from 'next/navigation'
import { DaybookAppearance } from '@/components/layout/daybook-appearance'
import { PageShell } from '@/components/layout/page-shell'
import { LogoutSection } from '@/components/account/logout-section'
import { AiSettingsSection } from '@/components/settings/ai-settings-section'
import { DataSourcesSection } from '@/components/settings/data-sources-section'
import { ExternalTokenSection } from '@/components/settings/external-token-section'
import { HealthDataSection } from '@/components/settings/health-data-section'
import { HiddenMealsSection } from '@/components/settings/hidden-meals-section'
import { OnboardingSection } from '@/components/settings/onboarding-section'
import { ProfileVisibilitySection } from '@/components/settings/profile-visibility-section'
import { SettingsDetail } from '@/components/settings/settings-detail'
import { SettingsHub } from '@/components/settings/settings-hub'
import { readPanel, settings, settingsUrl, type Panel } from '@/components/settings/settings-index'
import { TaggedMealsSection } from '@/components/settings/tagged-meals-section'
import { WeatherSection } from '@/components/settings/weather-section'
import './settings.css'

const panels = {
  appearance: DaybookAppearance,
  onboarding: OnboardingSection,
  weather: WeatherSection,
  health: HealthDataSection,
  tokens: ExternalTokenSection,
  ai: AiSettingsSection,
  delivery: TaggedMealsSection,
  visibility: ProfileVisibilitySection,
  hidden: HiddenMealsSection,
  sources: DataSourcesSection,
  logout: LogoutSection,
} satisfies Record<Panel, React.ComponentType>

function SettingsContent() {
  const params = useSearchParams()
  const panel = readPanel(params.get('panel'))
  const query = params.get('q') ?? ''
  if (!panel) {
    return (
      <PageShell className="settings-hub">
        <SettingsHub initialQuery={query} />
      </PageShell>
    )
  }
  const Content = panels[panel]
  return (
    <SettingsDetail key={panel} title={settings[panel][0]} back={settingsUrl(query)}>
      <Content />
    </SettingsDetail>
  )
}

export default function SettingsPage() {
  return (
    <Suspense fallback={<PageShell><div className="h-14 w-48 animate-pulse rounded-xl bg-muted" /></PageShell>}>
      <SettingsContent />
    </Suspense>
  )
}
