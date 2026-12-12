"use client";

import { Modal, type ModalProps } from "@carbon/react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";

/** Swap the question into the open Carbon dialog, like the purchase order composer. */
export function GuardedDraftModal({
  dirty, busy, launcherButtonRef, onRequestClose, onRequestSubmit, children, ...props
}: ModalProps & { dirty?: boolean; busy?: boolean }) {
  const [confirming, setConfirming] = useState(false);
  const lastField = useRef<HTMLElement | null>(null);
  const restoreFocus = useRef(false);
  const closeState = useRef({ busy, confirming, dirty, onRequestClose });
  // Carbon keeps the Escape callback from when the modal opened.
  useLayoutEffect(() => {
    closeState.current = { busy, confirming, dirty, onRequestClose };
  }, [busy, confirming, dirty, onRequestClose]);

  const automaticLauncher = useRef<HTMLElement | null>(null);
  const open = props.open;
  const guarded = dirty !== undefined;
  useLayoutEffect(() => {
    if (open && guarded && !launcherButtonRef) {
      const focused = document.activeElement;
      automaticLauncher.current = focused instanceof HTMLElement ? focused : null;
    }
  }, [open, guarded, launcherButtonRef]);

  useEffect(() => {
    if (!confirming && restoreFocus.current) {
      lastField.current?.focus();
      restoreFocus.current = false;
    }
  }, [confirming]);

  const requestClose = useCallback<NonNullable<ModalProps["onRequestClose"]>>((event) => {
    const { busy, confirming, dirty, onRequestClose } = closeState.current;
    if (busy) return;
    if (confirming) {
      restoreFocus.current = true;
      setConfirming(false);
    } else if (dirty) {
      setConfirming(true);
    } else {
      onRequestClose?.(event);
    }
  }, []);

  return (
    <Modal
      {...props}
      launcherButtonRef={launcherButtonRef ?? (guarded ? automaticLauncher : undefined)}
      modalHeading={confirming ? "Discard what you typed?" : props.modalHeading}
      passiveModal={confirming ? false : props.passiveModal}
      primaryButtonText={confirming ? "Discard changes" : props.primaryButtonText}
      secondaryButtonText={confirming ? "Keep editing" : props.secondaryButtonText}
      primaryButtonDisabled={confirming ? false : props.primaryButtonDisabled}
      selectorPrimaryFocus={confirming ? ".cds--modal-footer .cds--btn--secondary" : props.selectorPrimaryFocus}
      preventCloseOnClickOutside={confirming || props.preventCloseOnClickOutside}
      danger={confirming || props.danger}
      onRequestClose={requestClose}
      onRequestSubmit={(event) => {
        if (confirming) {
          setConfirming(false);
          onRequestClose?.(event);
        } else {
          onRequestSubmit?.(event);
        }
      }}
    >
      {guarded ? <div
        hidden={confirming}
        style={confirming ? undefined : { display: "contents" }}
        onFocusCapture={(event) => {
          if (event.target instanceof HTMLElement) lastField.current = event.target;
        }}
      >
        {children}
      </div> : children}
      {confirming && <p>Your changes will be lost if you close this form.</p>}
    </Modal>
  );
}
