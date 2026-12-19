"use client";

import { Button, InlineNotification, Modal } from "@carbon/react";
import { Archive, Undo } from "@carbon/icons-react";
import { useEffect, useState } from "react";
import styles from "./party-archive-actions.module.css";

export function PartyArchiveAction({
  kind, name, archived, onConfirm, disabled = false,
}: {
  kind: "customer" | "supplier";
  name: string;
  archived: boolean;
  onConfirm: () => Promise<void>;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!open || busy) return;
    const close = (event: KeyboardEvent) => {
      if (event.key === "Escape") { event.preventDefault();setOpen(false); }
    };
    window.addEventListener("keydown", close, true);
    return () => window.removeEventListener("keydown", close, true);
  }, [open, busy]);
  async function confirm() {
    setBusy(true);setError(null);
    try { await onConfirm();setOpen(false); }
    catch (err) { setError(err instanceof Error ? err.message : `Could not ${archived ? "restore" : "archive"} ${kind}.`); }
    finally { setBusy(false); }
  }
  return <>
    <Button
      kind={archived ? "primary" : "tertiary"}
      renderIcon={archived ? Undo : Archive}
      disabled={disabled}
      onClick={() => { setError(null);setOpen(true); }}
    >{archived ? "Restore to active" : `Archive ${kind}`}</Button>
    {open ? <Modal
      open
      modalHeading={`${archived ? "Restore" : "Archive"} ${name}?`}
      primaryButtonText={busy ? "Saving…" : archived ? "Restore to active" : `Archive ${kind}`}
      secondaryButtonText="Cancel"
      primaryButtonDisabled={busy}
      onRequestClose={() => { if (!busy) setOpen(false); }}
      onRequestSubmit={() => void confirm()}
      size="sm"
    >
      <p className={styles.confirmation}>{archived
        ? `This ${kind} will return to the active list and become available for new transactions.`
        : `This ${kind} will move to Archived and stay out of new transaction pickers. You can restore it at any time.`}</p>
      <p className={styles.confirmation}>Contacts, terms and available history stay linked. This does not create payments or change stock.</p>
      {error ? <InlineNotification kind="error" title="Could not save" subtitle={error} hideCloseButton lowContrast /> : null}
    </Modal> : null}
  </>;
}
