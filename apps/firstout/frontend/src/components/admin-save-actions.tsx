"use client";

import { Button, InlineNotification } from "@carbon/react";
import { useEffect } from "react";
import { draftNavigationLink, preventDraftUnload } from "@/lib/draft-navigation";
import styles from "./administration.module.css";

export function confirmDiscardChanges(dirty: boolean, message = "Discard the unsaved changes?") {
  return !dirty || window.confirm(message);
}

export function useAdminDraftNavigation(dirty: boolean, saving: boolean, message?: string, onDiscard?: () => void) {
  useEffect(() => {
    if (!dirty) return;

    function confirmNavigation(event: MouseEvent) {
      if (!draftNavigationLink(event)) return;
      if (saving || !confirmDiscardChanges(dirty, message)) {
        event.preventDefault();
        event.stopPropagation();
      } else {
        onDiscard?.();
      }
    }

    window.addEventListener("beforeunload", preventDraftUnload);
    document.addEventListener("click", confirmNavigation, true);
    return () => {
      window.removeEventListener("beforeunload", preventDraftUnload);
      document.removeEventListener("click", confirmNavigation, true);
    };
  }, [dirty, saving, message, onDiscard]);
}

export function AdminSaveActions({
  canMutate, saving, onSave, onDiscard, dirty, saveDisabled = false,
}: {
  canMutate: boolean;
  saving: boolean;
  onSave?: () => void;
  saveDisabled?: boolean;
  onDiscard: () => void;
  dirty: boolean;
}) {
  useAdminDraftNavigation(canMutate && dirty, saving, undefined, onDiscard);

  if (!canMutate) {
    return <InlineNotification kind="info" title="Read only" subtitle="You do not have permission to change settings." hideCloseButton lowContrast />;
  }

  return (
    <div className={styles.saveActions}>
      <span role="status">{dirty ? "Unsaved changes" : ""}</span>
      <Button kind="secondary" disabled={saving || !dirty} onClick={onDiscard}>
        Discard changes
      </Button>
      <Button type={onSave ? "button" : "submit"} disabled={saving || !dirty || saveDisabled} onClick={onSave}>
        {saving ? "Saving…" : "Save changes"}
      </Button>
    </div>
  );
}
