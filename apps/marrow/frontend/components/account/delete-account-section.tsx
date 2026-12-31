'use client'

import { useState } from 'react'
import { useRouter } from 'next/navigation'
import { useQueryClient } from '@tanstack/react-query'
import { Button } from '@f0rge/ui'
import { PasswordInput, useForm } from '@f0rge/ui/forms'
import { SettingsSection } from '@/components/settings/settings-section'
import { useDeleteAccount } from '@/lib/api/hooks'
import { handleMutationError } from '@f0rge/ui/api'

export function DeleteAccountSection() {
  const router = useRouter()
  const queryClient = useQueryClient()
  const [confirmDelete, setConfirmDelete] = useState(false)
  const deleteAccount = useDeleteAccount()

  const form = useForm({
    mode: 'controlled',
    initialValues: { password: '' },
    validate: {
      password: (value) => (value ? null : 'Password is required'),
    },
    onValuesChange: () => setConfirmDelete(false),
  })

  const handleDelete = async () => {
    if (!form.values.password || deleteAccount.isPending) return
    if (!confirmDelete) {
      setConfirmDelete(true)
      return
    }
    const { password } = form.getValues()
    try {
      await deleteAccount.mutateAsync({ password })
      queryClient.clear()
      router.replace('/login')
    } catch (err) {
      handleMutationError(err, 'Failed to delete account')
    }
  }

  return (
    <SettingsSection id="account-deletion" title="Delete account">
      <p className="text-sm text-muted-foreground">
        Permanently deletes your account and all data. This cannot be undone.
      </p>

      <PasswordInput
        key={form.key('password')}
        label="Password"
        autoComplete="current-password"
        {...form.getInputProps('password')}
      />

      <div className="flex flex-wrap gap-2">
        <Button
          type="button"
          variant="destructive"
          onClick={handleDelete}
          disabled={!form.values.password || deleteAccount.isPending}
        >
          {deleteAccount.isPending
            ? 'Deleting…'
            : confirmDelete
              ? 'Confirm delete'
              : 'Delete my account'}
        </Button>
        {confirmDelete && (
          <Button
            type="button"
            variant="outline"
            disabled={deleteAccount.isPending}
            onClick={() => {
              form.reset()
              setConfirmDelete(false)
            }}
          >
            Cancel
          </Button>
        )}
      </div>
    </SettingsSection>
  )
}
