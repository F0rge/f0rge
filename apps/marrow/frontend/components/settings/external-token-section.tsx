'use client'

import { useState } from 'react'
import { toast } from 'sonner'
import { Copy } from 'lucide-react'
import { Button, FetchError, Input, formatDisplayDateTime } from '@f0rge/ui'
import { handleMutationError } from '@f0rge/ui/api'
import { TextInput } from '@f0rge/ui/forms'
import {
  useCreateExternalToken,
  useExternalTokens,
  useRevokeExternalToken,
} from '@/lib/api/hooks'
import type { ExternalApiTokenItem } from '@/lib/api/types'
import { ConfirmActionDialog } from '@/components/people/confirm-action-dialog'
import { SettingsSection } from './settings-section'

const MCP_CONFIG_SNIPPET = `[mcp_servers.marrow]
url = "https://mcp.marrow-health.com/mcp"
bearer_token_env_var = "MARROW_MCP_TOKEN"`

function tokenMeta(token: ExternalApiTokenItem): string | null {
  if (!token.created_at) return null
  return formatDisplayDateTime(token.created_at)
}

export function ExternalTokenSection() {
  const tokens = useExternalTokens()
  const create = useCreateExternalToken()
  const revoke = useRevokeExternalToken()
  const [name, setName] = useState('')
  const [revealed, setRevealed] = useState<{ id: string; name: string; token: string } | null>(null)
  const [confirm, setConfirm] = useState<ExternalApiTokenItem | null>(null)

  const handleCreate = async () => {
    const trimmed = name.trim()
    if (!trimmed || create.isPending || revealed) return
    try {
      const result = await create.mutateAsync(trimmed)
      setRevealed(result)
      create.reset()
      setName('')
      toast.success('Token created. Copy it now.')
    } catch (err) {
      handleMutationError(err, 'Failed to create token')
    }
  }

  const handleRevoke = async (tokenId: string) => {
    try {
      await revoke.mutateAsync(tokenId)
      setConfirm(null)
      if (revealed?.id === tokenId) setRevealed(null)
      toast.success('Token revoked')
    } catch (err) {
      handleMutationError(err, 'Failed to revoke token')
    }
  }

  const handleCopy = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text)
      toast.success('Copied to clipboard')
    } catch (err) {
      handleMutationError(err, 'Copy failed — select and copy manually')
    }
  }

  const rows = tokens.data?.tokens ?? []

  return (
    <>
      <SettingsSection title="Connect a client">
        <p>Tokens give an MCP client access to your Marrow data until you revoke them.</p>
        <form className="grid gap-3" onSubmit={(event) => {
          event.preventDefault()
          void handleCreate()
        }}>
          <TextInput
            label="Name"
            placeholder="Example laptop"
            autoComplete="off"
            value={name}
            onChange={(event) => setName(event.currentTarget.value)}
            maxLength={64}
          />
          <Button
            type="submit"
            className="justify-self-start"
            disabled={create.isPending || !name.trim() || Boolean(revealed)}
          >
            {create.isPending ? 'Creating…' : 'Create token'}
          </Button>
        </form>

        {revealed && (
          <div className="grid min-w-0 gap-3 rounded-xl bg-muted p-4">
            <p role="status">Copy the token for {revealed.name} now. It will only appear once.</p>
            <Input
              readOnly
              value={revealed.token}
              aria-label={`Secret for ${revealed.name}`}
              autoComplete="off"
              spellCheck={false}
              className="w-full min-w-0 font-mono"
            />
            <div className="flex flex-wrap gap-2">
              <Button type="button" variant="outline" onClick={() => handleCopy(revealed.token)}>
                <Copy />Copy token
              </Button>
              <Button type="button" variant="ghost" onClick={() => setRevealed(null)}>Dismiss</Button>
            </div>
          </div>
        )}
      </SettingsSection>

      <SettingsSection title="Active tokens">
        {tokens.isLoading ? (
          <p className="text-sm text-muted-foreground">Loading tokens…</p>
        ) : tokens.isError ? (
          <FetchError message="Could not load tokens." onRetry={() => tokens.refetch()} />
        ) : rows.length === 0 ? (
          <p className="text-sm text-muted-foreground">No tokens yet.</p>
        ) : (
          <ul className="divide-y divide-border" aria-label="External access tokens">
            {rows.map((token) => {
              const meta = tokenMeta(token)
              return (
                <li key={token.id} className="flex items-center justify-between gap-3 py-2">
                  <div className="min-w-0">
                    <p className="font-medium">{token.name}</p>
                    {meta && <p className="mt-1 text-sm text-muted-foreground">Created {meta}</p>}
                  </div>
                  <Button
                    type="button"
                    variant="outline"
                    aria-label={`Revoke ${token.name}`}
                    disabled={revoke.isPending}
                    onClick={() => setConfirm(token)}
                  >
                    Revoke
                  </Button>
                </li>
              )
            })}
          </ul>
        )}
      </SettingsSection>
      <SettingsSection title="Connect Codex">
        <details>
          <summary className="cursor-pointer py-2 font-medium">Codex configuration</summary>
          <div className="mt-2 grid min-w-0 gap-3">
            <p className="text-sm text-muted-foreground">
              Add this to <code>~/.codex/config.toml</code>. Set <code>MARROW_MCP_TOKEN</code> in
              the environment that launches Codex, then restart Codex. Keep the token out of
              configuration files and version control.
            </p>
            <pre tabIndex={0} className="rounded-xl bg-muted p-3 text-xs leading-relaxed">{MCP_CONFIG_SNIPPET}</pre>
            <Button
              type="button"
              variant="outline"
              className="justify-self-start"
              onClick={() => handleCopy(MCP_CONFIG_SNIPPET)}
            >
              <Copy />Copy configuration
            </Button>
          </div>
        </details>
      </SettingsSection>
      {confirm && (
        <ConfirmActionDialog
          open
          title="Revoke access?"
          description={`Clients using “${confirm.name}” will lose access immediately.`}
          destructive
          pending={revoke.isPending}
          onOpenChange={(open) => { if (!open && !revoke.isPending) setConfirm(null) }}
          confirmLabel="Revoke token"
          onConfirm={() => void handleRevoke(confirm.id)}
        />
      )}
    </>
  )
}
