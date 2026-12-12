"use client";

import { useRef, useState } from "react";

import { ActionModal } from "@/components/action-modal";

type Confirmation = {
  heading: string;
  description: string;
  primaryText: string;
  secondaryText?: string;
  danger?: boolean;
  onSubmit: () => Promise<void>;
};

/** Keep one dialog at screen level, even when its launcher is in a table or inspector. */
export function useActionConfirmation() {
  const [action, setAction] = useState<Confirmation | null>(null);
  const launcher = useRef<HTMLElement | null>(null);

  function confirm(element: HTMLElement, nextAction: Confirmation) {
    launcher.current = element;
    setAction(nextAction);
  }

  return {
    confirm,
    confirmation: (
      <ActionModal
        open={action !== null}
        heading={action?.heading ?? ""}
        primaryText={action?.primaryText ?? ""}
        secondaryText={action?.secondaryText}
        danger={action?.danger}
        launcherButtonRef={launcher}
        selectorPrimaryFocus=".cds--modal-footer .cds--btn--secondary"
        onClose={() => setAction(null)}
        onSubmit={async () => {
          if (!action) return;
          await action.onSubmit();
          setAction(null);
        }}
      >
        <p>{action?.description}</p>
      </ActionModal>
    ),
  };
}
