"use client";

import {
  Button,
  FileUploaderDropContainer,
  FileUploaderItem,
  InlineNotification,
  Stack,
  Table,
  TableBody,
  TableCell,
  TableContainer,
  TableHead,
  TableHeader,
  TableRow,
} from "@carbon/react";
import type { ComponentProps, CSSProperties, ReactNode } from "react";

export function plural(count: number, word: string): string {
  return `${count} ${word}${count === 1 ? "" : "s"}`;
}

/** A standing notice about the document: no close button, unlike the outcome of an action. */
export function DocumentNotice(props: ComponentProps<typeof InlineNotification>) {
  return <InlineNotification hideCloseButton lowContrast {...props} />;
}

export function ImportedHistoryNotice({ document }: { document: string }) {
  return (
    <DocumentNotice
      kind="info"
      title="Imported history; payments and opening balances were not imported"
      subtitle={`This ${document} is read-only. Source totals are preserved; payment status and balances are not imported.`}
    />
  );
}

/** The whole page when a form or document cannot load. */
export function DocumentUnavailable({ heading, notice, back }: {
  heading: string;
  notice: ReactNode;
  back: { href: string; label: string };
}) {
  return (
    <Stack gap={5}>
      <h1 className="cds--type-heading-05">{heading}</h1>
      {notice}
      <div><Button kind="tertiary" href={back.href}>{back.label}</Button></div>
    </Stack>
  );
}

export type DocumentColumn<T> = {
  header?: ReactNode;
  cell: (row: T) => ReactNode;
  className?: string;
};

/**
 * A document's own few rows: lines, payments, files. Plain on purpose; a list someone searches or
 * pages through is a data table (`createWorkspaceTable`, ADR 0008). Falsy columns are left out.
 */
export function DocumentTable<T>({ title, description, columns, rows, rowKey, rowStyle, empty, table, scrollClassName }: {
  title?: string;
  description?: string;
  columns: readonly (DocumentColumn<T> | false)[];
  rows: readonly T[];
  rowKey: (row: T, index: number) => string;
  rowStyle?: (row: T) => CSSProperties | undefined;
  /** One full-width row when there are none. */
  empty?: string;
  table?: { size?: ComponentProps<typeof Table>["size"]; "aria-label"?: string; "aria-labelledby"?: string };
  /** Wraps the table in a box that scrolls on its own. */
  scrollClassName?: string;
}) {
  const shown = columns.filter((column) => column !== false);
  const content = (
    <Table {...table}>
      <TableHead>
        <TableRow>
          {shown.map((column, index) => <TableHeader key={index} className={column.className}>{column.header}</TableHeader>)}
        </TableRow>
      </TableHead>
      <TableBody>
        {empty && rows.length === 0 ? (
          <TableRow><TableCell colSpan={shown.length}>{empty}</TableCell></TableRow>
        ) : rows.map((row, rowIndex) => (
          <TableRow key={rowKey(row, rowIndex)} style={rowStyle?.(row)}>
            {shown.map((column, index) => <TableCell key={index} className={column.className}>{column.cell(row)}</TableCell>)}
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
  return (
    <TableContainer title={title} description={description}>
      {scrollClassName ? <div className={scrollClassName}>{content}</div> : content}
    </TableContainer>
  );
}

/** One row of a `firstout-sale-summary` list. */
export function SummaryRow({ label, total = false, children }: { label: ReactNode; total?: boolean; children?: ReactNode }) {
  return (
    <div className={`firstout-sale-summary__row${total ? " firstout-sale-summary__row--total" : ""}`}>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/** One PDF, dropped or picked; `file` shows under the box until removed. */
export function PdfField({ file, onChange, labelText, disabled }: {
  file: File | null;
  onChange: (file: File | null) => void;
  labelText: string;
  disabled?: boolean;
}) {
  return (
    <div>
      <p className="cds--label">PDF</p>
      <FileUploaderDropContainer
        disabled={disabled}
        accept={["application/pdf", ".pdf"]}
        labelText={labelText}
        multiple={false}
        onAddFiles={(_, { addedFiles }) => {
          const added = addedFiles[0];
          if (!disabled && added && !added.invalidFileType) onChange(added);
        }}
      />
      {file ? (
        <FileUploaderItem name={file.name} status="complete" onDelete={() => { if (!disabled) onChange(null); }} />
      ) : null}
    </div>
  );
}

type TextKey<T> = { [K in keyof T]-?: T[K] extends string ? K : never }[keyof T];

/** `text("name")` gives a text field the draft's value and its change handler. */
export function textFields<T>(draft: T, patch: (patch: Partial<T>) => void) {
  return (key: TextKey<T>) => ({
    value: draft[key] as string,
    onChange: (event: { target: { value: string } }) => patch({ [key]: event.target.value } as Partial<T>),
  });
}
