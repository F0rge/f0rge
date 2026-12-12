/** A plain same-app link activation that would replace the current page. */
export function draftNavigationLink(event: MouseEvent): HTMLAnchorElement | null {
  if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return null;
  const link = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>("a[href]") : null;
  if (!link || (link.target && link.target !== "_self") || link.hasAttribute("download")) return null;
  const { origin, pathname, search } = new URL(link.href);
  const current = window.location;
  if (origin !== current.origin || (pathname === current.pathname && search === current.search)) return null;
  return link;
}

export function preventDraftUnload(event: BeforeUnloadEvent) {
  event.preventDefault();
  event.returnValue = true;
}

export const draftHistoryEvent = "firstout:draft-history";

// Next handles popstate synchronously. Give a mounted draft the first chance to
// stop the event before Next unmounts the editor, even when auth hydrates later.
export const draftHistoryBootstrap = `
  window.addEventListener("popstate", function (event) {
    if (!window.dispatchEvent(new Event(${JSON.stringify(draftHistoryEvent)}, { cancelable: true }))) {
      event.stopImmediatePropagation();
    }
  });
`;
