'use client'

import { Button } from '@f0rge/ui'
import { useOnboardingTour } from '@/components/onboarding/onboarding-provider'
import { SettingsSection } from './settings-section'

export function OnboardingSection() {
  const { startTour, isRunning } = useOnboardingTour()
  return (
    <SettingsSection title="App tour">
      <p className="text-sm text-muted-foreground">
        See how to log a day, customize your check-in and explore your history.
      </p>
      <Button type="button" disabled={isRunning} onClick={() => startTour({ replay: true })}>
        {isRunning ? 'Tour in progress…' : 'Replay app tour'}
      </Button>
    </SettingsSection>
  )
}
