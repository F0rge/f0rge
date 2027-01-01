'use client'

import { useState } from 'react'
import { Button, FetchError, useDebouncedValue } from '@f0rge/ui'
import { TextInput } from '@f0rge/ui/forms'
import { PeerAvatar } from '@/components/people/peer-avatar'
import { SettingsSection } from '@/components/settings/settings-section'
import { SettingsDetail } from '@/components/settings/settings-detail'
import {
  useAcceptConnection,
  useConnections,
  useDeleteConnection,
  useSendConnectionRequest,
  useUserSearch,
} from '@/lib/api/hooks/social'
import { getErrorDetail } from '@f0rge/ui/api'
import { toast } from 'sonner'
import type { ConnectionItem, ConnectionStatus, UserSearchItem } from '@/lib/api/types/social'

export default function ConnectionsClient() {
  const connections = useConnections()
  const [handle, setHandle] = useState('')
  const [error, setError] = useState<string | null>(null)
  const debouncedQuery = useDebouncedValue(handle, 300)
  const search = useUserSearch(debouncedQuery)
  const send = useSendConnectionRequest()
  const accept = useAcceptConnection()
  const remove = useDeleteConnection()

  const onSend = async (targetHandle: string) => {
    setError(null)
    try {
      await send.mutateAsync(targetHandle)
      toast.success('Connection request sent')
    } catch (err) {
      setError(getErrorDetail(err, 'Could not send request'))
    }
  }

  const data = connections.data
  const showResults = handle === debouncedQuery && debouncedQuery.trim().length >= 3
  const onError = (err: unknown) => toast.error(getErrorDetail(err, 'Could not update connection'))

  return (
    <SettingsDetail title="Connections">
      <SettingsSection>
        <TextInput
          id="add-handle"
          label="Find by @handle"
          value={handle}
          onChange={(e) => {
            setHandle(e.currentTarget.value.toLowerCase().replace(/^@/, ''))
            setError(null)
          }}
          placeholder="Enter at least 3 characters"
          autoCapitalize="none"
          autoComplete="off"
          spellCheck={false}
          maxLength={30}
        />
        {showResults && (
          <div className="space-y-2">
            {search.isLoading && (
              <p className="text-sm text-muted-foreground">Searching…</p>
            )}
            {search.isError && (
              <p role="alert" className="text-sm text-destructive">Could not search users.</p>
            )}
            {search.data?.users.length === 0 && !search.isLoading && (
              <p className="text-sm text-muted-foreground">No users match that prefix.</p>
            )}
            {search.data?.users.map((user) => (
              <SearchResultRow
                key={user.handle}
                user={user}
                sendPending={send.isPending && send.variables === user.handle}
                acceptPending={accept.isPending}
                removePending={remove.isPending}
                onSend={() => void onSend(user.handle)}
                onAccept={() => {
                  if (user.connection_id) accept.mutate(user.connection_id, { onError })
                }}
                onCancelOutgoing={() => {
                  if (user.connection_id) remove.mutate(user.connection_id, { onError })
                }}
              />
            ))}
          </div>
        )}
        {error && <p role="alert" className="text-sm text-destructive">{error}</p>}
      </SettingsSection>

      {connections.isError ? (
        <FetchError message="Could not load connections." onRetry={() => connections.refetch()} />
      ) : connections.isLoading && <div className="mt-5 h-16 animate-pulse rounded-lg bg-muted" />}
      <SettingsSection title="Incoming requests">
        {data?.pending_incoming.map((item) => (
          <ConnectionRow
            key={item.id}
            item={item}
            actions={
              <>
                <Button size="sm" onClick={() => accept.mutate(item.id, { onError })} disabled={accept.isPending}>
                  Accept
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => remove.mutate(item.id, { onError })}
                  disabled={remove.isPending}
                >
                  Decline
                </Button>
              </>
            }
          />
        ))}
        {data?.pending_incoming.length === 0 && (
          <p className="text-sm text-muted-foreground">No incoming requests.</p>
        )}
      </SettingsSection>

      <SettingsSection title="Outgoing">
        {data?.pending_outgoing.map((item) => (
          <ConnectionRow
            key={item.id}
            item={item}
            actions={
              <Button size="sm" variant="outline" onClick={() => remove.mutate(item.id, { onError })} disabled={remove.isPending}>
                Cancel
              </Button>
            }
          />
        ))}
        {data?.pending_outgoing.length === 0 && (
          <p className="text-sm text-muted-foreground">No pending outgoing requests.</p>
        )}
      </SettingsSection>

      <SettingsSection title="Connected">
        {data?.accepted.map((item) => (
          <ConnectionRow
            key={item.id}
            item={item}
            actions={
              <Button size="sm" variant="outline" onClick={() => remove.mutate(item.id, { onError })} disabled={remove.isPending}>
                Remove
              </Button>
            }
          />
        ))}
        {data?.accepted.length === 0 && (
          <p className="text-sm text-muted-foreground">No connections yet.</p>
        )}
      </SettingsSection>
    </SettingsDetail>
  )
}

function SearchResultRow({
  user,
  sendPending,
  acceptPending,
  removePending,
  onSend,
  onAccept,
  onCancelOutgoing,
}: {
  user: UserSearchItem
  sendPending: boolean
  acceptPending: boolean
  removePending: boolean
  onSend: () => void
  onAccept: () => void
  onCancelOutgoing: () => void
}) {
  const action = statusAction(user.connection_status, {
    sendPending,
    acceptPending,
    removePending,
    onSend,
    onAccept,
    onCancelOutgoing,
  })

  return (
    <div className="people-row">
      <PeerAvatar
        handle={user.handle}
        avatarDefaultIndex={user.avatar_default_index}
        hasCustomAvatar={user.has_custom_avatar}
      />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium">@{user.handle}</p>
        {user.display_name && (
          <p className="text-xs text-muted-foreground">{user.display_name}</p>
        )}
      </div>
      <div className="shrink-0">{action}</div>
    </div>
  )
}

function statusAction(
  status: ConnectionStatus,
  opts: {
    sendPending: boolean
    acceptPending: boolean
    removePending: boolean
    onSend: () => void
    onAccept: () => void
    onCancelOutgoing: () => void
  },
): React.ReactNode {
  switch (status) {
    case 'connected':
      return <span className="text-xs font-medium text-muted-foreground">Connected</span>
    case 'pending_outgoing':
      return (
        <Button size="sm" variant="outline" onClick={opts.onCancelOutgoing} disabled={opts.removePending}>
          Cancel request
        </Button>
      )
    case 'pending_incoming':
      return (
        <Button size="sm" onClick={opts.onAccept} disabled={opts.acceptPending}>
          Accept
        </Button>
      )
    default:
      return (
        <Button size="sm" onClick={opts.onSend} disabled={opts.sendPending}>
          Send request
        </Button>
      )
  }
}

function ConnectionRow({
  item,
  actions,
}: {
  item: ConnectionItem
  actions: React.ReactNode
}) {
  return (
    <div className="people-row">
      <PeerAvatar
        handle={item.user.handle}
        avatarDefaultIndex={item.user.avatar_default_index}
        hasCustomAvatar={item.user.has_custom_avatar}
      />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium">@{item.user.handle}</p>
        {item.user.display_name && (
          <p className="text-xs text-muted-foreground">{item.user.display_name}</p>
        )}
      </div>
      <div className="flex shrink-0 gap-2">{actions}</div>
    </div>
  )
}
