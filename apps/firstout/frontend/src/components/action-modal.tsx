"use client";

import { InlineNotification, Stack } from "@carbon/react";
import { GuardedDraftModal } from "./guarded-draft-modal";
import { useRef, useState, type ReactNode, type RefObject } from "react";

/** Keep failed actions in the confirmation dialog so staff can retry. */
export function ActionModal({
  open, heading, primaryText, secondaryText = "Cancel", danger, primaryDisabled,
  launcherButtonRef, selectorPrimaryFocus, onClose, onSubmit, children, draftDirty,
}: {
  open: boolean;
  heading: string;
  primaryText: string;
  secondaryText?: string;
  danger?: boolean;
  primaryDisabled?: boolean;
  launcherButtonRef?: RefObject<HTMLElement | null>;
  selectorPrimaryFocus?: string;
  onClose: () => void;
  /** Throw to keep the dialog open with the message; close it yourself on success. */
  onSubmit: () => Promise<void>;
  children?: ReactNode;
  draftDirty?: boolean;
}) {
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const submitting = useRef(false);

  async function submit() {
    if (!open || primaryDisabled || submitting.current) return;
    submitting.current = true;
    setBusy(true);
    setError(null);
    try {
      await onSubmit();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Something went wrong.");
    } finally {
      submitting.current = false;
      setBusy(false);
    }
  }

  return (
    <GuardedDraftModal
      dirty={draftDirty}
      busy={busy}
      open={open}
      danger={danger}
      modalHeading={heading}
      primaryButtonText={busy ? "Working…" : primaryText}
      secondaryButtonText={secondaryText}
      primaryButtonDisabled={busy || primaryDisabled}
      launcherButtonRef={launcherButtonRef}
      selectorPrimaryFocus={selectorPrimaryFocus}
      onRequestClose={() => {
        if (submitting.current) return;
        setError(null);
        onClose();
      }}
      onRequestSubmit={() => void submit()}
    >
      <Stack gap={5}>
        {error && (
          <InlineNotification kind="error" title="Not done" subtitle={error} hideCloseButton lowContrast role="alert" />
        )}
        {children}
      </Stack>
    </GuardedDraftModal>
  );
}
