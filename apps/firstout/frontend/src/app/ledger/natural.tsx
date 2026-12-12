import { naturalBalance } from "@/lib/books-maths";
import { formatZarCents as money } from "@/lib/money";

/** A balance on the account's own side; see naturalBalance. */
export function Natural({ value, type }: { value: string | number; type: string }) {
  const { amount, side } = naturalBalance(value, type);
  return (
    <>
      {money(amount)}
      {side && (
        <small className="book-side" title={side === "Dr" ? "Debit balance" : "Credit balance"}>
          {" "}
          {side}
        </small>
      )}
    </>
  );
}
