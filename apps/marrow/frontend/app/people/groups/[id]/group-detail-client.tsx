'use client'

import { useState } from 'react'
import { useParams, useRouter } from 'next/navigation'
import { Badge, Button } from '@f0rge/ui'
import { TextInput, useForm } from '@f0rge/ui/forms'
import { FetchError } from '@f0rge/ui'
import { ConfirmActionDialog } from '@/components/people/confirm-action-dialog'
import { PeerAvatar } from '@/components/people/peer-avatar'
import { SettingsSection } from '@/components/settings/settings-section'
import { SettingsDetail } from '@/components/settings/settings-detail'
import { useAccount } from '@/lib/api/hooks/account'
import {
  useAcceptGroupInvite,
  useConnections,
  useDeleteGroup,
  useGroup,
  useInviteToGroup,
  useRemoveGroupMember,
  useRenameGroup,
  useDeclineGroupInvite,
} from '@/lib/api/hooks/social'
import { getErrorDetail } from '@f0rge/ui/api'
import { toast } from 'sonner'
import type { GroupMember } from '@/lib/api/types/social'

type ConfirmAction = 'leave' | 'delete' | 'remove'

export default function GroupDetailClient() {
  const params = useParams<{ id: string }>()
  const router = useRouter()
  const groupId = params.id
  const account = useAccount()
  const group = useGroup(groupId)
  const connections = useConnections()
  const renameGroup = useRenameGroup()
  const deleteGroup = useDeleteGroup()
  const inviteToGroup = useInviteToGroup()
  const acceptInvite = useAcceptGroupInvite()
  const removeMember = useRemoveGroupMember()

  const declineInvite = useDeclineGroupInvite()
  const [inviteError, setInviteError] = useState<string | null>(null)
  const [confirm, setConfirm] = useState<{ action: ConfirmAction; handle?: string } | null>(null)

  const inviteForm = useForm({
    mode: 'controlled',
    initialValues: { handle: '' },
    validate: {
      handle: (value) => (value.length >= 3 ? null : 'Enter a handle'),
    },
  })

  const myHandle = account.data?.handle ?? ''
  const data = group.data
  const isOwner = data?.my_role === 'owner'
  const isInvited = data?.my_status === 'invited'

  const inviteHandle = inviteForm.values.handle.trim().toLowerCase().replace(/^@/, '')
  const connectedPreview = connections.data?.accepted.find((item) => item.user.handle === inviteHandle)?.user
  const joined = data?.members.filter((member) => member.status === 'joined').length

  const onInvite = inviteForm.onSubmit(async () => {
    if (!data) return
    setInviteError(null)
    if (!connectedPreview) {
      setInviteError('You can only invite connected people')
      return
    }
    try {
      await inviteToGroup.mutateAsync({ id: data.id, handle: connectedPreview.handle })
      toast.success('Invite sent')
      inviteForm.reset()
    } catch (err) {
      setInviteError(getErrorDetail(err, 'Could not send invite'))
    }
  })

  const runConfirm = async () => {
    if (!data || !confirm) return
    try {
      if (confirm.action === 'delete') {
        await deleteGroup.mutateAsync(data.id)
        toast.success('Group deleted')
        router.push('/people/groups')
        return
      }
      const handle = confirm.handle ?? myHandle
      await removeMember.mutateAsync({ id: data.id, handle })
      if (confirm.action === 'leave') {
        toast.success('Left group')
        router.push('/people/groups')
      } else {
        toast.success('Member removed')
      }
      setConfirm(null)
    } catch (err) {
      toast.error(getErrorDetail(err, 'Action failed'))
    }
  }

  const confirmCopy = (() => {
    if (!confirm || !data) return null
    if (confirm.action === 'delete') {
      return {
        title: 'Delete group?',
        description: `"${data.name}" and all members will be removed. This cannot be undone.`,
        confirmLabel: 'Delete group',
        destructive: true,
      }
    }
    if (confirm.action === 'leave') {
      return {
        title: 'Leave group?',
        description: `You will leave "${data.name}".`,
        confirmLabel: 'Leave group',
        destructive: true,
      }
    }
    return {
      title: 'Remove member?',
      description: `@${confirm.handle} will be removed from "${data.name}".`,
      confirmLabel: 'Remove',
      destructive: true,
    }
  })()

  return (
    <SettingsDetail title={data?.name ?? 'Group'} back="/people/groups" backLabel="Back to groups">
      {group.isError && (
        <FetchError message="Could not load group." onRetry={() => group.refetch()} />
      )}

      {data && isInvited && (
        <SettingsSection>
          <p className="flex-1 text-sm">You have been invited to this group.</p>
          <Button
            size="sm"
            onClick={async () => {
              try {
                await acceptInvite.mutateAsync(data.id)
                toast.success('Joined group')
              } catch (err) {
                toast.error(getErrorDetail(err, 'Could not accept invite'))
              }
            }}
            disabled={declineInvite.isPending || acceptInvite.isPending}
          >
            Accept
          </Button>
          <Button
            size="sm"
            variant="outline"
            onClick={() => declineInvite.mutate(data.id, {
              onSuccess: () => router.push('/people/groups'),
              onError: (err) => toast.error(getErrorDetail(err, 'Could not decline invite')),
            })}
            disabled={declineInvite.isPending || acceptInvite.isPending}
          >
            Decline
          </Button>
        </SettingsSection>
      )}

      {data && isOwner && (
        <SettingsSection>
          <GroupNameForm
            key={data.id + data.name}
            initial={data.name}
            pending={renameGroup.isPending}
            save={async (name) => {
              try {
                await renameGroup.mutateAsync({ id: data.id, name })
                toast.success('Group renamed')
              } catch (err) {
                toast.error(getErrorDetail(err, 'Could not rename group'))
              }
            }}
          />
        </SettingsSection>
      )}

      {data && data.my_status === 'joined' && (
        <SettingsSection>
          <form onSubmit={onInvite} className="grid gap-3">
            <TextInput
              key={inviteForm.key('handle')}
              label="Invite a connection"
              placeholder="their_handle"
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              list="group-connections"
              className="flex-1"
              {...inviteForm.getInputProps('handle')}
            />
            <Button
              type="submit"
              disabled={inviteToGroup.isPending || !connectedPreview}
              className="justify-self-start"
            >
              Invite
            </Button>
          </form>
          <datalist id="group-connections">
            {connections.data?.accepted.map(({ user }) => <option key={user.handle} value={user.handle} />)}
          </datalist>
          {connections.isError && (
            <FetchError message="Could not load connections." onRetry={() => connections.refetch()} />
          )}
          {connectedPreview && (
            <div className="people-row">
              <PeerAvatar
                handle={connectedPreview.handle}
                avatarDefaultIndex={connectedPreview.avatar_default_index}
                hasCustomAvatar={connectedPreview.has_custom_avatar}
              />
              <div className="min-w-0 flex-1">
                <p className="text-sm font-medium">@{connectedPreview.handle}</p>
                {connectedPreview.display_name && (
                  <p className="text-xs text-muted-foreground">{connectedPreview.display_name}</p>
                )}
              </div>
            </div>
          )}
          {inviteHandle.length >= 3 && connections.data && !connectedPreview && (
            <p className="text-xs text-muted-foreground">Only connected people can be invited.</p>
          )}
          {inviteError && <p role="alert" className="text-sm text-destructive">{inviteError}</p>}
        </SettingsSection>
      )}

      <SettingsSection title={joined === undefined ? 'Members' : `Members (${joined})`}>
        <div>
          {group.isLoading && <p className="text-sm text-muted-foreground">Loading members…</p>}
          {data?.members.map((member) => (
            <MemberRow
              key={member.handle}
              member={member}
              canRemove={isOwner && !!myHandle && member.handle !== myHandle && member.role !== 'owner'}
              onRemove={() => setConfirm({ action: 'remove', handle: member.handle })}
            />
          ))}
        </div>
      </SettingsSection>

      {data && data.my_status === 'joined' && !isOwner && (
        <div className="mt-6">
          <Button
            type="button"
            variant="outline"
            className="text-destructive hover:text-destructive"
            onClick={() => setConfirm({ action: 'leave' })}
          >
            Leave group
          </Button>
        </div>
      )}

      {data && isOwner && (
        <div className="mt-6">
          <Button
            type="button"
            variant="destructive"
            onClick={() => setConfirm({ action: 'delete' })}
          >
            Delete group
          </Button>
        </div>
      )}

      {confirmCopy && (
        <ConfirmActionDialog
          open={confirm !== null}
          onOpenChange={(open) => {
            if (!open) setConfirm(null)
          }}
          title={confirmCopy.title}
          description={confirmCopy.description}
          confirmLabel={confirmCopy.confirmLabel}
          destructive={confirmCopy.destructive}
          pending={deleteGroup.isPending || removeMember.isPending}
          onConfirm={runConfirm}
        />
      )}
    </SettingsDetail>
  )
}

function MemberRow({
  member,
  canRemove,
  onRemove,
}: {
  member: GroupMember
  canRemove: boolean
  onRemove: () => void
}) {
  return (
    <div className="people-row">
      <PeerAvatar
        handle={member.handle}
        avatarDefaultIndex={member.avatar_default_index}
        hasCustomAvatar={member.has_custom_avatar}
      />
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <p className="text-sm font-medium">@{member.handle}</p>
          {member.role === 'owner' && (
            <Badge variant="outline" className="text-[10px]">
              Owner
            </Badge>
          )}
          {member.status === 'invited' && (
            <Badge variant="secondary" className="text-[10px]">
              Pending
            </Badge>
          )}
        </div>
        {member.display_name && (
          <p className="text-xs text-muted-foreground">{member.display_name}</p>
        )}
      </div>
      {canRemove && (
        <Button type="button" size="sm" variant="outline" onClick={onRemove}>
          Remove
        </Button>
      )}
    </div>
  )
}


function GroupNameForm({ initial, save, pending }: {
  initial: string
  save: (name: string) => Promise<void>
  pending: boolean
}) {
  const form = useForm({ initialValues: { name: initial } })
  const name = form.values.name.trim()
  const disabled = pending || !name || name === initial
  return (
    <form onSubmit={form.onSubmit(() => { if (!disabled) return save(name) })} className="grid gap-3">
      <TextInput label="Group name" maxLength={60} {...form.getInputProps('name')} />
      <Button type="submit" disabled={disabled} className="justify-self-start">
        {pending ? 'Saving…' : 'Save name'}
      </Button>
    </form>
  )
}
