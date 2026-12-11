"use client";

import {
  InlineNotification,
  Pagination,
  Search,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
} from "@carbon/react";
import { keepPreviousData, useQuery, type QueryKey } from "@tanstack/react-query";
import { useEffect, useState, type ReactNode } from "react";

import { PageLoading, StaleRows } from "@/components/page-loading";
import { ApiError, PAGE_SIZES, type ListParams, type Page } from "@/lib/api";

export type RecordsColumn<T> = {
  key: string;
  header: string;
  render: (row: T) => ReactNode;
};

type Props<T> = {
  title: string;
  description?: string;
  columns: RecordsColumn<T>[];
  /** Names the list `load` reads. Key the component by its filters, so page and search start over. */
  queryKey: QueryKey;
  load: (params: ListParams) => Promise<Page<T>>;
  rowId: (row: T, index: number) => string;
  searchPlaceholder?: string;
  emptyText?: string;
  /** Render nothing when the API has no such route (404), e.g. an older API deploy. */
  hideWhenMissing?: boolean;
};

/** Server-paged read-only Carbon table with a search box. */
export function RecordsTable<T>({
  title,
  description,
  columns,
  queryKey,
  load,
  rowId,
  searchPlaceholder = "Search",
  emptyText = "Nothing to show.",
  hideWhenMissing = false,
}: Props<T>) {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState<number>(PAGE_SIZES[1]);
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");

  useEffect(() => {
    const timer = setTimeout(() => {
      setDebounced(query);
      setPage(1);
    }, 300);
    return () => clearTimeout(timer);
  }, [query]);

  const records = useQuery({
    queryKey: [...queryKey, { page, pageSize, q: debounced }],
    queryFn: () => load({ limit: pageSize, offset: (page - 1) * pageSize, q: debounced || undefined }),
    placeholderData: keepPreviousData,
  });
  const rows = records.data?.items ?? [];
  const total = records.data?.total ?? 0;
  const unavailable = hideWhenMissing && records.error instanceof ApiError && records.error.status === 404;
  const error = records.error ? records.error.message || "Failed to load." : null;

  if (unavailable) {
    return null;
  }

  return (
    <Stack gap={4}>
      {error ? (
        <InlineNotification kind="error" title="Error" subtitle={error} lowContrast hideCloseButton />
      ) : null}
      <Search
        labelText={searchPlaceholder}
        placeholder={searchPlaceholder}
        size="md"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />
      {records.isPending ? (
        <PageLoading
          label={`Loading ${title.toLowerCase()}…`}
          title={title}
          description={description}
          columns={columns.map(({ header }) => header)}
          pagination
          size="sm"
        />
      ) : <>
      <StaleRows stale={records.isPlaceholderData}>
      <TableContainer title={title} description={description} aria-busy={records.isFetching}>
        <Table size="sm">
          <TableHead>
            <TableRow>
              {columns.map((column) => (
                <TableHeader key={column.key}>{column.header}</TableHeader>
              ))}
            </TableRow>
          </TableHead>
          <TableBody>
            {rows.length === 0 ? (
              <TableRow>
                <TableCell colSpan={columns.length}>{emptyText}</TableCell>
              </TableRow>
            ) : (
              rows.map((row, index) => (
                <TableRow key={rowId(row, index)}>
                  {columns.map((column) => (
                    <TableCell key={column.key}>{column.render(row)}</TableCell>
                  ))}
                </TableRow>
              ))
            )}
          </TableBody>
        </Table>
      </TableContainer>
      </StaleRows>
      <Pagination
        page={page}
        pageSize={pageSize}
        pageSizes={[...PAGE_SIZES]}
        totalItems={total}
        onChange={({ page: nextPage, pageSize: nextSize }) => {
          setPage(nextPage);
          setPageSize(nextSize);
        }}
      />
      </>}
    </Stack>
  );
}
