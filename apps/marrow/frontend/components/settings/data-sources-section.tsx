import { SettingsNext, SettingsSection } from './settings-section'

export function DataSourcesSection() {
  return (
    <>
      <SettingsSection title="Check-ins">
        <p>You enter your daily ratings, symptoms, routines and notes in Marrow.</p>
      </SettingsSection>
      <SettingsSection title="Weather">
        <p>Open-Meteo provides a weather snapshot when you check in.</p>
        <SettingsNext href="/settings?panel=weather">Weather settings</SettingsNext>
      </SettingsSection>
      <SettingsSection title="Health data">
        <p>Sleep, heart rate, heart rate variability and steps come from CSV or JSON files you import.</p>
        <SettingsNext href="/settings?panel=health">Import health data</SettingsNext>
      </SettingsSection>
    </>
  )
}
