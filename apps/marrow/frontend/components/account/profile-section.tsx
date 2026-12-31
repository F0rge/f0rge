'use client'

import { useRef, useState } from 'react'
import { toast } from 'sonner'
import { Upload } from 'lucide-react'
import { Button, FetchError } from '@f0rge/ui'
import { TextInput, useForm } from '@f0rge/ui/forms'
import { UserAvatar } from '@/components/account/user-avatar'
import { SettingsSection } from '@/components/settings/settings-section'
import { useAccount, useUpdateAccount, useUploadAvatar, useDeleteAvatar } from '@/lib/api/hooks'
import { getErrorDetail, handleMutationError } from '@f0rge/ui/api'
import type { Account } from '@/lib/api/types'
import { HandleField, useHandleStatus } from './handle-field'

const acceptedTypes = ['image/jpeg', 'image/png', 'image/webp', 'image/heic', 'image/heif']

export function ProfileSection() {
  const account = useAccount()
  return (
    <SettingsSection id="account-profile" title="Profile">
      {account.data ? <ProfileForm account={account.data} /> : account.isError ? (
        <FetchError message="Could not load your account." onRetry={() => account.refetch()} />
      ) : <div className="h-52 animate-pulse rounded-xl bg-muted" />}
    </SettingsSection>
  )
}

function AvatarEditor({ hasPhoto }: { hasPhoto: boolean }) {
  const input = useRef<HTMLInputElement>(null)
  const upload = useUploadAvatar()
  const remove = useDeleteAvatar()
  const busy = upload.isPending || remove.isPending

  async function changePhoto(file?: File) {
    if (file && !acceptedTypes.includes(file.type)) {
      toast.error('Use a JPEG, PNG, WebP or HEIC image')
      return
    }
    if (file && file.size > 5 * 1024 * 1024) {
      toast.error('Image must be 5 MB or smaller')
      return
    }
    try {
      if (file) await upload.mutateAsync(file)
      else await remove.mutateAsync()
      toast.success(file ? 'Profile photo updated' : 'Profile photo removed')
    } catch (error) {
      handleMutationError(error, 'Could not update your profile photo')
    }
  }

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-4">
        <UserAvatar size="md" />
        <input
          ref={input}
          type="file"
          hidden
          aria-label="Profile photo"
          accept={acceptedTypes.join(',')}
          onChange={(event) => {
            const file = event.currentTarget.files?.[0]
            event.currentTarget.value = ''
            if (file) void changePhoto(file)
          }}
        />
        <Button type="button" variant="outline" onClick={() => input.current?.click()} disabled={busy}>
          <Upload size={16} />{upload.isPending ? 'Uploading…' : 'Upload photo'}
        </Button>
        {hasPhoto && (
          <Button type="button" variant="ghost" onClick={() => void changePhoto()} disabled={busy}>
            {remove.isPending ? 'Removing…' : 'Remove photo'}
          </Button>
        )}
      </div>
      <p className="text-sm text-muted-foreground">JPEG, PNG, WebP or HEIC up to 5 MB.</p>
    </div>
  )
}

function ProfileForm({ account }: { account: Account }) {
  const update = useUpdateAccount()
  const [handleError, setHandleError] = useState<string | null>(null)
  const form = useForm({
    initialValues: { displayName: account.display_name ?? '', handle: '' },
    onValuesChange: () => setHandleError(null),
  })
  const status = useHandleStatus(account.handle ? '' : form.values.handle)
  const settingHandle = !account.handle && status.state === 'available'
  const displayName = form.values.displayName.trim() || null
  const canSave = (displayName !== account.display_name || settingHandle)
    && (status.state === 'empty' || settingHandle) && !update.isPending

  const submit = form.onSubmit(async () => {
    if (!canSave) return
    try {
      await update.mutateAsync({
        display_name: displayName,
        ...(settingHandle && { handle: status.normalized }),
      })
      toast.success('Profile updated')
    } catch (error) {
      if (settingHandle) setHandleError(getErrorDetail(error, 'Could not save your profile'))
      else handleMutationError(error, 'Could not save your profile')
    }
  })

  return (
    <>
      <AvatarEditor hasPhoto={account.has_custom_avatar} />
      <dl className="space-y-2">
        <div className="flex flex-wrap justify-between gap-2">
          <dt className="text-muted-foreground">Email</dt><dd>{account.email}</dd>
        </div>
        {account.handle && (
          <div className="flex flex-wrap justify-between gap-2">
            <dt className="text-muted-foreground">Handle</dt><dd>@{account.handle}</dd>
          </div>
        )}
      </dl>
      <form className="space-y-4" onSubmit={submit}>
        {!account.handle && (
          <HandleField
            value={form.values.handle}
            onChange={(value) => form.setFieldValue('handle', value)}
            status={status}
            error={handleError}
          />
        )}
        <TextInput label="Display name" placeholder="Optional" maxLength={100} {...form.getInputProps('displayName')} />
        <Button type="submit" disabled={!canSave}>{update.isPending ? 'Saving…' : 'Save profile'}</Button>
      </form>
    </>
  )
}
