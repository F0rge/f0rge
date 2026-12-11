import { addIsoDays } from "./dates";

/** Default due date for a statement sale: issue date + customer terms, else team terms. */
export function statementDueDate(
  issueDate: string,
  customerTermsDays: number | null | undefined,
  teamTermsDays: number | undefined,
): string {
  const days = customerTermsDays ?? teamTermsDays ?? 30;
  return addIsoDays(issueDate, days);
}
