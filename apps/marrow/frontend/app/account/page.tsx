import Link from 'next/link'
import { ChevronRight } from 'lucide-react'
import { AccountNavigation } from '@/components/account/account-navigation'
import { ProfileSection } from '@/components/account/profile-section'
import { PasswordSection } from '@/components/account/password-section'
import { ExportDataSection } from '@/components/account/export-data-section'
import { DeleteAccountSection } from '@/components/account/delete-account-section'
import { SettingsSection } from '@/components/settings/settings-section'
import { SettingsDetail } from '@/components/settings/settings-detail'
import './account.css'

export default function AccountPage() {
  return (
    <SettingsDetail title="Account" sidebar={<AccountNavigation />}>
      <ProfileSection />
      <PasswordSection />
      <ExportDataSection />
      <SettingsSection title="Session" id="account-session">
        <Link href="/settings?panel=logout" className="flex min-h-11 items-center justify-between hover:text-primary">
          Log out <ChevronRight size={17} aria-hidden />
        </Link>
      </SettingsSection>
      <DeleteAccountSection />
    </SettingsDetail>
  )
}
