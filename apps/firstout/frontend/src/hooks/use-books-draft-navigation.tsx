"use client";

import { useRouter } from "next/navigation";
import { useEffectEvent, useLayoutEffect, useRef } from "react";

import { confirmDiscardChanges } from "@/components/admin-save-actions";
import { useActionConfirmation } from "@/hooks/use-action-confirmation";
import { draftHistoryEvent, draftNavigationLink, preventDraftUnload } from "@/lib/draft-navigation";

const discardQuestion = "Discard what you typed?";

function historyIndex() {
  // The Navigation API gives the direction and distance of multi-entry traversals.
  const navigation = (window as Window & { navigation?: { currentEntry: { index: number } | null } }).navigation;
  return navigation?.currentEntry?.index;
}

export function useBooksDraftNavigation(dirty: boolean, saving: boolean) {
  const router = useRouter();
  const { confirm, confirmation } = useActionConfirmation();
  const bypass = useRef(false);

  function leave(proceed: () => void) {
    bypass.current = true;
    proceed();
  }

  function requestLeave(proceed: () => void, launcher: HTMLElement) {
    if (saving) return;
    if (!dirty) {
      proceed();
      return;
    }
    confirm(launcher, {
      heading: discardQuestion,
      description: "Your changes will be lost if you leave this form.",
      primaryText: "Discard changes",
      secondaryText: "Keep editing",
      danger: true,
      onSubmit: async () => leave(proceed),
    });
  }

  const askToFollow = useEffectEvent((link: HTMLAnchorElement, launcher: HTMLElement) => {
    const { pathname, search, hash } = new URL(link.href);
    requestLeave(() => {
      // A search result can unmount when the confirmation takes focus.
      if (link.isConnected) link.click();
      else router.push(pathname + search + hash);
    }, launcher);
  });
  const canTraverse = useEffectEvent(() => !saving && confirmDiscardChanges(true, discardQuestion));

  useLayoutEffect(() => {
    if (!dirty) return;
    // popstate fires after the URL changes. Stop Next's listener on a refusal and
    // restore the history entry, preserving both the mounted editor and the stack.
    const { pathname, search } = window.location;
    const index = historyIndex();
    let restoring = false;

    function onDraftHistory(event: Event) {
      if (bypass.current) return;
      if (restoring) {
        restoring = false;
        event.preventDefault();
        return;
      }
      if (window.location.pathname === pathname && window.location.search === search) return;
      if (canTraverse()) {
        bypass.current = true;
        return;
      }
      event.preventDefault();
      restoring = true;
      const destination = historyIndex();
      window.history.go(index !== undefined && destination !== undefined ? index - destination : 1);
    }

    function onClick(event: MouseEvent) {
      if (bypass.current) return;
      const link = draftNavigationLink(event);
      if (!link || link.hasAttribute("data-sku-link")) return;
      event.preventDefault();
      event.stopPropagation();
      const focused = document.activeElement;
      askToFollow(link, focused instanceof HTMLElement && focused !== document.body ? focused : link);
    }

    function beforeUnload(event: BeforeUnloadEvent) {
      if (!bypass.current) preventDraftUnload(event);
    }

    window.addEventListener(draftHistoryEvent, onDraftHistory);
    window.addEventListener("beforeunload", beforeUnload);
    document.addEventListener("click", onClick, true);
    return () => {
      window.removeEventListener(draftHistoryEvent, onDraftHistory);
      window.removeEventListener("beforeunload", beforeUnload);
      document.removeEventListener("click", onClick, true);
    };
  }, [dirty]);

  return { confirmation, leave, requestLeave };
}
