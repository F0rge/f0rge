"use client";

import { Button, InlineNotification, SkeletonText, Stack } from "@carbon/react";
import { useQuery, useQueryClient, type QueryClient, type QueryKey } from "@tanstack/react-query";
import { useParams, useRouter } from "next/navigation";
import { useState, type ComponentType, type ReactNode } from "react";

import { ErrorNotice } from "@/components/error-notice";
import { LoadingField, LoadingRegion } from "@/components/page-loading";
import { usePageError } from "@/hooks/use-page-error";
import type { AuthUser } from "@/lib/api";
import { useAuth } from "@/lib/auth";
import { currentForWrite, getCurrentQueryData } from "@/lib/query-client";

/** Runs one kind of write at a time-of-click: `busy` while it runs, its failure in the page's notice. */
export function useDocumentAction(setError: (message: string | null) => void) {
  const [busy, setBusy] = useState(false);

  /**
   * True when the action worked. Pass `failure: null` from a confirmation dialog: the error is
   * thrown on, and the dialog shows it. `leaves` keeps `busy` after success, for an action that
   * ends in a navigation, so its button stays disabled until the page is gone.
   */
  async function run(
    failure: string | null,
    action: () => Promise<unknown>,
    { leaves = false, onError }: { leaves?: boolean; onError?: (error: unknown) => void } = {},
  ): Promise<boolean> {
    setBusy(true);
    setError(null);
    try {
      await action();
      if (!leaves) setBusy(false);
      return true;
    } catch (err) {
      setBusy(false);
      if (failure === null) throw err;
      setError(err instanceof Error ? err.message : failure);
      onError?.(err);
      return false;
    }
  }

  return { busy, run };
}

/**
 * What a page loads beside its document. `error` joins the page's notice. While `pending`, the
 * skeleton stays up over a page that is already mounted, so the page's own loads are not held back:
 * it returns null until then.
 */
type Related = { pending?: boolean; error?: Error | null; [extra: string]: unknown };

export type DocumentPageProps<T, R = Related> = ReturnType<typeof useDocumentAction> & {
  data: T;
  related: R;
  user: AuthUser | null;
  /** False while the document refreshes or after that failed: writes based on it wait. */
  current: boolean;
  /** The document as cached now, undefined unless current: check it when a dialog submits. */
  latest: () => T | undefined;
  /** Show a write's result without another read. */
  store: (update: (data: T) => T) => T | undefined;
  /** Reload everything the document appears in; also restarts a load from before the write. */
  refresh: () => Promise<unknown>;
  /** `store`, then `refresh` without waiting for it. */
  save: (update: (data: T) => T) => T | undefined;
  setError: (message: string | null) => void;
  setSuccess: (message: string | null) => void;
  /** The success and error notices, for the page to place. */
  messages: ReactNode;
};

type DocumentDefinition<T, R extends Related> = {
  queryKey: (id: string) => QueryKey;
  load: (id: string, client: QueryClient) => Promise<T>;
  /** Shown when a failed load has no message of its own. */
  loadFailure: string;
  /** Query keys a write makes stale. */
  refreshes: readonly QueryKey[];
  /** A hook: queries that start with the document's own, or that the page waits for. */
  useRelated?: (data: T | undefined, user: AuthUser | null) => R;
  Loading: ComponentType<{ user: AuthUser | null }>;
  Missing: ComponentType<{ error: string | null; retry: () => void }>;
  /** The loaded page; it only ever sees a document. */
  Page: ComponentType<DocumentPageProps<T, R>>;
};

const nothingRelated = () => ({});

/** Declare a document's `[id]` page once, at module level (ADR 0010). */
export function createDocumentPage<T, R extends Related = Related>(definition: DocumentDefinition<T, R>) {
  const { Loading, Missing, Page, refreshes } = definition;
  const useRelated = definition.useRelated ?? (nothingRelated as () => R);

  function Content({ id }: { id: string }) {
    const { user } = useAuth();
    const client = useQueryClient();
    const queryKey = definition.queryKey(id);
    const detail = useQuery({ queryKey, queryFn: () => definition.load(id, client), enabled: Boolean(user && id) });
    const related = useRelated(detail.data, user);
    const { error, setError } = usePageError(detail.error ?? related.error ?? null, definition.loadFailure);
    const [success, setSuccess] = useState<string | null>(null);
    const action = useDocumentAction(setError);

    const data = detail.data;

    if (detail.isError && data === undefined) return <Missing error={error} retry={() => void detail.refetch()} />;

    const refresh = () => Promise.all(refreshes.map((key) => client.invalidateQueries({ queryKey: key })));
    const store = (update: (data: T) => T) =>
      client.setQueryData<T>(queryKey, (cached) => (cached === undefined ? undefined : update(cached)));
    const save = (update: (data: T) => T) => {
      const saved = store(update);
      void refresh();
      return saved;
    };
    const messages = (
      <>
        {success ? (
          <InlineNotification
            kind="success"
            title="Done"
            subtitle={success}
            onCloseButtonClick={() => setSuccess(null)}
            lowContrast
          />
        ) : null}
        <ErrorNotice error={error} onClose={() => setError(null)} />
      </>
    );
    return (
      <>
        {data === undefined || related.pending ? <Loading user={user} /> : null}
        {data === undefined ? null : (
          <Page
            {...action}
            {...{ data, related, user, store, refresh, save, setError, setSuccess, messages }}
            current={currentForWrite(detail)}
            latest={() => getCurrentQueryData<T>(client, queryKey)}
          />
        )}
      </>
    );
  }

  return function DocumentPage() {
    const { id } = useParams<{ id: string }>();
    return <Content key={id} id={id} />;
  };
}

type Back = { href: string; label: string };

export function BackButton({ href, label }: Back) {
  const router = useRouter();
  return <Button kind="ghost" size="sm" onClick={() => router.push(href)}>{`← ${label}`}</Button>;
}

/** Back link, number and party line of a books document; tags and extra lines follow as children. */
export function DocumentHeading({ back, number, party, children }: {
  back: Back;
  number: string;
  party: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div>
      <BackButton {...back} />
      <h1 className="cds--type-productive-heading-04" style={{ marginTop: "0.5rem" }}>{number}</h1>
      <p className="cds--type-body-01">{party}</p>
      {children}
    </div>
  );
}

/** The skeleton under that heading: the same back link, an action row, then the document's own sections. */
export function DocumentLoading({ back, label, actionWidths, children }: {
  back: Back;
  label: string;
  actionWidths: readonly string[];
  children: ReactNode;
}) {
  return (
    <Stack gap={6}>
      <div style={{ alignSelf: "flex-start" }}><BackButton {...back} /></div>
      <LoadingRegion label={label}>
        <Stack gap={6}>
          <div aria-hidden="true">
            <SkeletonText heading width="14rem" />
            <SkeletonText width="min(24rem, 85%)" />
            <SkeletonText width="5rem" />
          </div>
          <Stack gap={4} orientation="horizontal" aria-hidden="true">
            {actionWidths.map((width, index) => <LoadingField key={index} width={width} height="3rem" />)}
          </Stack>
          {children}
        </Stack>
      </LoadingRegion>
    </Stack>
  );
}
