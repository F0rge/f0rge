'use client'

import { useRouter } from 'next/navigation'
import Link from 'next/link'
import { Button } from '@f0rge/ui'
import { SettingsSection } from '@/components/settings/settings-section'
import { useLogout } from '@/lib/api/hooks'
import { handleMutationError } from '@f0rge/ui/api'

export function LogoutSection() {
  const router = useRouter()
  const logout = useLogout()

  const handleLogout = async () => {
    try {
      await logout.mutateAsync()
      router.replace('/login')
    } catch (err) {
      handleMutationError(err, 'Could not log out')
    }
  }

  return (
    <SettingsSection>
      <p>End your session on this device?</p>
      <div className="flex items-center gap-4">
        <Button type="button" onClick={handleLogout} disabled={logout.isPending}>
          {logout.isPending ? 'Logging out…' : 'Log out'}
        </Button>
        {!logout.isPending && <Link className="py-2 text-sm text-muted-foreground" href="/settings">Cancel</Link>}
      </div>
    </SettingsSection>
  )
}
