'use client'

import { useState } from 'react'
import { Button, FetchError } from '@f0rge/ui'
import { useForm } from '@f0rge/ui/forms'
import { getErrorDetail } from '@f0rge/ui/api'
import { toast } from 'sonner'
import { HandleField, useHandleStatus } from '@/components/account/handle-field'
import { HubRow } from '@/components/customize/hub-row'
import { SettingsSection } from '@/components/settings/settings-section'
import { SettingsDetail } from '@/components/settings/settings-detail'
import { useAccount, useUpdateAccount } from '@/lib/api/hooks'
import { useConnections, useGroups, useMealTags } from '@/lib/api/hooks/social'

function ClaimHandle() {
  const account = useAccount()
  const updateAccount = useUpdateAccount()
  const [error, setError] = useState<string | null>(null)
  const form = useForm({
    initialValues: { handle: '' },
    onValuesChange: () => setError(null),
  })
  const status = useHandleStatus(form.values.handle)
  const handleSave = form.onSubmit(async () => {
    if (status.state !== 'available' || updateAccount.isPending) return
    try {
      await updateAccount.mutateAsync({ handle: status.normalized })
      toast.success('Handle claimed')
    } catch (err) {
      setError(getErrorDetail(err, 'Could not claim handle'))
    }
  })

  if (account.isError) return <FetchError message="Could not load your handle." onRetry={() => account.refetch()} />
  if (!account.data || account.data.handle) return null

  return (
    <SettingsSection title="Claim your handle">
      <form onSubmit={handleSave} className="space-y-4">
        <HandleField
          value={form.values.handle}
          onChange={(value) => form.setFieldValue('handle', value)}
          status={status}
          error={error}
        />
        <Button type="submit" disabled={updateAccount.isPending || status.state !== 'available'}>
          {updateAccount.isPending ? 'Saving…' : 'Claim handle'}
        </Button>
      </form>
    </SettingsSection>
  )
}

export default function PeopleClient() {
  const connections = useConnections()
  const groups = useGroups()
  const mealTags = useMealTags()
  const pendingIncoming = connections.data?.pending_incoming.length ?? 0
  const pendingGroupInvites = groups.data?.filter((g) => g.my_status === 'invited').length ?? 0
  const pendingMealTags = mealTags.data?.incoming_pending.length ?? 0

  const hubItems = [
    {
      href: '/people/connections',
      title: pendingIncoming > 0 ? `Connections (${pendingIncoming} pending)` : 'Connections',
      description: 'Send requests and manage people you can tag on meals.',
    },
    {
      href: '/people/groups',
      title:
        pendingGroupInvites > 0
          ? `Groups (${pendingGroupInvites} invite${pendingGroupInvites === 1 ? '' : 's'})`
          : 'Groups',
      description: 'Organize connected people into named groups.',
    },
    {
      href: '/people/tags',
      title:
        pendingMealTags > 0
          ? `Tagged meals (${pendingMealTags} pending)`
          : 'Tagged meals',
      description: 'Review meal tags waiting for your approval.',
    },
  ]

  return (
    <SettingsDetail title="People">
      <div data-tour="people-hub">
        <ClaimHandle />
        <nav aria-label="People">
          {hubItems.map((item) => <HubRow key={item.href} {...item} />)}
        </nav>
      </div>
    </SettingsDetail>
  )
}
