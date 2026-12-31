'use client'

import { useState } from 'react'
import Link from 'next/link'
import { ChevronRight } from 'lucide-react'
import { Badge, Button } from '@f0rge/ui'
import { TextInput, useForm } from '@f0rge/ui/forms'
import { FetchError } from '@f0rge/ui'
import { SettingsSection } from '@/components/settings/settings-section'
import { SettingsDetail } from '@/components/settings/settings-detail'
import {
  useAcceptGroupInvite,
  useCreateGroup,
  useDeclineGroupInvite,
  useGroups,
} from '@/lib/api/hooks/social'
import { getErrorDetail } from '@f0rge/ui/api'
import { toast } from 'sonner'
import type { GroupListItem } from '@/lib/api/types/social'

export default function GroupsClient() {
  const groups = useGroups()
  const createGroup = useCreateGroup()
  const acceptInvite = useAcceptGroupInvite()
  const declineInvite = useDeclineGroupInvite()
  const [error, setError] = useState<string | null>(null)
  const form = useForm({
    mode: 'controlled',
    initialValues: { name: '' },
    validate: {
      name: (value) => (value.trim() ? null : 'Group name is required'),
    },
  })

  const onCreate = form.onSubmit(async (values) => {
    setError(null)
    try {
      await createGroup.mutateAsync(values.name.trim())
      toast.success('Group created')
      form.reset()
    } catch (err) {
      setError(getErrorDetail(err, 'Could not create group'))
    }
  })

  const onAccept = async (groupId: string) => {
    try {
      await acceptInvite.mutateAsync(groupId)
      toast.success('Joined group')
    } catch (err) {
      toast.error(getErrorDetail(err, 'Could not accept invite'))
    }
  }

  const onDecline = async (groupId: string) => {
    try {
      await declineInvite.mutateAsync(groupId)
      toast.success('Invite declined')
    } catch (err) {
      toast.error(getErrorDetail(err, 'Could not decline invite'))
    }
  }

  const items = groups.data ?? []
  const invited = items.filter((g) => g.my_status === 'invited')
  const joined = items.filter((g) => g.my_status === 'joined')

  return (
    <SettingsDetail title="Groups">
      <SettingsSection>
        <form onSubmit={onCreate} className="grid gap-3">
          <TextInput
            key={form.key('name')}
            label="Create a group"
            placeholder="Book club"
            maxLength={60}
            className="flex-1"
            {...form.getInputProps('name')}
          />
          <Button
            type="submit"
            disabled={createGroup.isPending || !form.values.name.trim()}
            className="justify-self-start"
          >
            {createGroup.isPending ? 'Creating…' : 'Create group'}
          </Button>
        </form>
        {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
      </SettingsSection>

      {groups.isError && (
        <FetchError message="Could not load groups." onRetry={() => groups.refetch()} />
      )}

      {invited.length > 0 && (
        <SettingsSection title="Invitations">
          {invited.map((group) => (
            <GroupRow
              key={group.id}
              group={group}
              actions={
                <>
                  <Button
                    size="sm"
                    onClick={() => onAccept(group.id)}
                    variant="outline"
                    disabled={acceptInvite.isPending || declineInvite.isPending}
                  >
                    Accept
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() => onDecline(group.id)}
                    disabled={acceptInvite.isPending || declineInvite.isPending}
                  >
                    Decline
                  </Button>
                </>
              }
            />
          ))}
        </SettingsSection>
      )}

      <SettingsSection title="Your groups">
        {groups.isLoading && (
          <p className="text-sm text-muted-foreground">Loading groups…</p>
        )}
        {!groups.isError && !groups.isLoading && joined.length === 0 && (
          <p className="text-sm text-muted-foreground">No groups yet.</p>
        )}
        {joined.map((group) => (
          <GroupRow key={group.id} group={group} href={`/people/groups/${group.id}`} />
        ))}
      </SettingsSection>
    </SettingsDetail>
  )
}

function GroupRow({
  group,
  href,
  actions,
}: {
  group: GroupListItem
  href?: string
  actions?: React.ReactNode
}) {
  const inner = (
    <div className="people-row">
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <p className="text-sm font-medium">{group.name}</p>
          <StatusChip status={group.my_status} role={group.my_role} />
        </div>
        <p className="text-xs text-muted-foreground">
          {group.member_count} member{group.member_count === 1 ? '' : 's'} · @{group.owner.handle}
        </p>
      </div>
      {href && <ChevronRight className="size-4 text-muted-foreground" aria-hidden />}
      {actions && <div className="flex shrink-0 gap-2">{actions}</div>}
    </div>
  )

  if (href) {
    return (
      <Link href={href} className="block transition-colors hover:opacity-80">
        {inner}
      </Link>
    )
  }

  return inner
}

function StatusChip({
  status,
  role,
}: {
  status: GroupListItem['my_status']
  role: GroupListItem['my_role']
}) {
  if (status === 'invited') {
    return (
      <Badge variant="secondary" className="text-[10px]">
        Invited
      </Badge>
    )
  }
  if (role === 'owner') {
    return (
      <Badge variant="outline" className="text-[10px]">
        Owner
      </Badge>
    )
  }
  return null
}
