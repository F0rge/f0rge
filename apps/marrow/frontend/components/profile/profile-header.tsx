'use client'

import { Share } from 'lucide-react'
import { Button, FetchError } from '@f0rge/ui'
import { toast } from 'sonner'
import { UserAvatar } from '@/components/account/user-avatar'
import { useAccount } from '@/lib/api/hooks'

export function ProfileHeader() {
  const account = useAccount()
  const data = account.data
  const handle = data?.handle

  const handleShare = async () => {
    if (!handle) return
    try {
      if (navigator.share) {
        await navigator.share({ text: `@${handle} on Marrow` })
      } else {
        await navigator.clipboard.writeText(`@${handle} on Marrow`)
        toast.success(`Copied @${handle}`)
      }
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') return
      toast.error('Could not share your profile. Copy your handle manually.')
    }
  }

  return (
    <header data-tour="profile-header" className="personal-title">
      {account.isError ? (
        <FetchError message="Could not load your profile." onRetry={() => account.refetch()} />
      ) : !data ? (
        <div className="h-14 w-52 animate-pulse rounded-xl bg-muted" />
      ) : (
        <>
          {data.has_custom_avatar && <UserAvatar size="lg" />}
          <div className="min-w-0">
            <h1>{data.display_name || (handle ? `@${handle}` : 'Profile')}</h1>
            {handle && data.display_name && <p className="text-sm text-muted-foreground">@{handle}</p>}
          </div>
          {handle && (
            <Button type="button" onClick={handleShare} aria-label="Share profile" variant="ghost" size="icon">
              <Share size={18} aria-hidden />
            </Button>
          )}
        </>
      )}
    </header>
  )
}
