/** A spreadsheet runs typed text starting with = + - @ tab or CR as a formula; numbers stay. */
export function safeCell(value: string): string {
  return /^[=+\-@\t\r]/.test(value) && !/^-?\d+(\.\d+)?$/.test(value) ? "'" + value : value;
}

export function csvText(headers: string[], rows: string[][]): string {
  const escapeCell = (value: string): string => `"${safeCell(value).replaceAll('"', '""')}"`;
  return [headers, ...rows].map((row) => row.map(escapeCell).join(",")).join("\n");
}

export function downloadCsv(filename: string, headers: string[], rows: string[][]): void {
  const blob = new Blob([csvText(headers, rows)], { type: "text/csv;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click();
  document.body.removeChild(anchor);
  URL.revokeObjectURL(url);
}
