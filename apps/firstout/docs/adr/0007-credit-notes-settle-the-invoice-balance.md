---
status: proposed
date: 2026-11-28
decided-by: coordinator, for Leo's review
---

# How a credit note settles an invoice

An invoice's balance counted payments only, while its credit note credits account 1200. A browser sweep on 28 November 2026 found an unpaid R115 invoice with a full credit note still showing R115 owing and accepting a R115 payment, and Aged AR differing from 1200 by exactly the credit notes. The invoice must say what 1200 says.

- **One balance.** `TaxInvoice.balance` = `total_inc_vat − amount_paid − amount_credited`, rounded to the cent, is defined once on the model (`models/tax_invoice.py`, Python and SQL) and every reader uses it: payments, bank-import allocations and suggestions, Aged AR, customer totals and the credit gate, deliveries, picks, PDFs, the record workspace and the MCP `invoices_find` lookup, which reports the same status and balance as the API (`invoices.payment_status_sql`).
- **`amount_credited` is stored**, kept like `amount_paid`. Only the credit-note seam writes it (`CreditNoteService._create_and_post`), under the invoice row lock its callers take: the books credit note, which always credits the whole invoice, and a completed return, which credits part or all of it. An invoice has at most one credit note (`credit_notes.invoice_id` is unique).
- **The balance may be negative.** An invoice paid and then credited leaves the customer in credit, which is what 1200 holds; screens show "In credit", never a negative amount owing. Staff sales have no refund payout. A verified storefront refund on an invoiced order (which needs the return's credit note first) debits 1200 and takes the refund off the invoice's `amount_paid`, never below zero (`storefront_refund_workflow.py`).
- **Status.** The stored `payment_status` keeps `unpaid | partially_paid | paid` and means what is left to collect after credit notes (`settlement.invoice_settlement_status`); a fully credited invoice is stored as `paid`. The API reports `credited` in `payment_status` and `status` when credit notes cover the whole invoice (`settlement.is_fully_credited`). A partly credited invoice reads unpaid, partially paid, paid, on statement or overdue for the remainder.
- **No payment once nothing is owing.** `PaymentService.assert_invoice_owing` refuses a payment or a bank-import allocation when the balance is zero or less. A fully credited invoice names its credit note ("INV-0042 has nothing left to pay: it was credited by CN-0007."); any other says "Invoice is already fully paid". A payment above the balance is refused as before.
- **Aged AR lists every non-zero balance**, customers in credit as negative lines, so its total reconciles to 1200. Differences that remain: manual or imported journals posted to 1200, which belong to no invoice; Cin7 archive invoices (`is_archive`), which the report leaves out; and `as_of`, which only ages the lines: the report lists current balances, so for a past date it will not match the trial balance at that date.
- **Customer totals count positive balances only.** Open and overdue totals, the `overdue` filter and the till/books credit gate (`crud/customer.py`, `payment_terms.invoice_overdue_predicate`) skip invoices in credit. Credit on one invoice is not netted against another, because nothing allocates it.
- **Deliveries and picks** take an invoice when nothing is left to collect and it is not fully credited (`settlement.assert_invoice_fulfillable`). They fulfil each line's invoiced quantity less completed returns (`DeliveriesService.deliverable_invoice_lines`, `StockReturnCRUD.returned_qty_by_invoice_line`) and refuse an invoice returned in full.
- **Existing data.** Migration `121_invoice_amount_credited`, per team: takes verified storefront refunds off `amount_paid`, from the 1200 lines of their posted journals, never below zero; copies each credit note's total onto its invoice; recomputes `payment_status` for those invoices only. Nothing else changes. Invoices where money was collected after a credit note, or that were paid and then credited, now show the customer in credit; the owner decides what to do with them.

## Considered options

- **Derive the credited amount by subquery** on `credit_notes`, with no stored column. Rejected: every filter, sort and total that reads the balance (Aged AR, customer totals, bank suggestions, the record workspace) would carry the join. A running total under the invoice lock is how `amount_paid` already works.
- **A fourth stored status, `credited`.** Rejected for rollback safety: a failed release puts the previous image back on the new schema ([P-020](../../../../docs/adr/data.md#p-020)), and that image must be able to read every row. `credited` is derived for the API instead.
- **Count a credit note as a payment** (add it to `amount_paid`). Rejected: cash received, payment PDFs, the sales VAT summary and the storefront refund rule read `amount_paid` as money in.
- **Aged AR lists positive balances only.** Rejected: it would differ from 1200 by every customer in credit.

## Consequences

- Code that reads what is owing uses `TaxInvoice.balance`. Writing `total_inc_vat − amount_paid` again reopens the bug.
- Known gaps, not built here: no refund payout for staff sales, so a customer in credit stays in credit in Firstout; no allocation of one invoice's credit to another; a return completed after a pick was created but before it is staged leaves that pick's lines at the old quantities.
- After a rollback, the previous image ignores `amount_credited`: credited invoices show as owing again and accept payment, and invoices whose refunds the migration took off `amount_paid` show the refund as owing. Rows it does not write stay right, and redeploying the new image fixes those screens. Rows it writes while it runs drift exactly as in the release window below, for as long as the rollback lasts, and migration 121 does not backfill again: run the same detection and fixes after the forward fix. Once 121 has run, a pre-merge commit cannot be released through the pipeline (`release_migrate` refuses a database that is ahead of the image), so recovery is a forward fix; the downgrade exists but is lossy for a refund that was clamped at zero.
- Release window: the previous image keeps serving until the new one is live, and it does not know this rule. A credit note it writes after migration 121 ran leaves `amount_credited` at zero; a storefront refund it verifies leaves `amount_paid` unchanged; any invoice it saves gets `payment_status` from payments alone. Detect after release: invoices whose `amount_credited` differs from their credit note's `total_inc_vat`; storefront refunds with a `financial_journal_id` and a `completed_at` after the migration ran; invoices whose `payment_status` differs from `invoice_settlement_status`. Re-running the migration's credit-note copy and status recompute is safe; re-running its refund step is not, because it subtracts again, so fix those invoices one by one.

## Checks for the owner

Read-only. Nobody has run them against production.

Run them per team, as the runtime role or the table owner, inside a read-only transaction with the team set. Row-level security is forced, so without the team set even the owner sees no rows, and an empty result would wrongly look like "nothing to report". A superuser or BYPASSRLS role is not needed and should not be used.

```sql
BEGIN TRANSACTION READ ONLY;
SELECT set_config('app.tenant_id', '<team uuid>', false);
SELECT count(*) FROM tax_invoices;  -- must be above zero, or the team is not set and the checks below see nothing
-- one of the checks below
ROLLBACK;
```

Each query starts with this CTE: storefront refunds that debited account 1200 against an invoice, the same rows the migration's refund step uses.

```sql
WITH refunded AS (
  SELECT r.team_id, so.invoice_id, count(DISTINCT r.id) AS refunds,
         sum(jl.debit_zar - jl.credit_zar) AS amount
  FROM ops_commerce_refunds r
  JOIN sales_orders so ON so.id = r.sales_order_id AND so.team_id = r.team_id
  JOIN journal_entries je ON je.id = r.financial_journal_id AND je.team_id = r.team_id
                         AND je.status = 'posted'
  JOIN journal_lines jl ON jl.entry_id = je.id AND jl.team_id = r.team_id
  JOIN accounts a ON a.id = jl.account_id AND a.team_id = r.team_id AND a.code = '1200'
  WHERE so.invoice_id IS NOT NULL
  GROUP BY r.team_id, so.invoice_id
  HAVING sum(jl.debit_zar - jl.credit_zar) <> 0
)
```

**A. Before the release: customers who will be in credit.** Each row is an invoice whose payments plus credit note exceed its total (money collected after a credit note, or paid then credited with no refund recorded). The migration leaves it as it is, and the owner decides.

```sql
SELECT ti.team_id, ti.invoice_number, ti.is_archive, round(ti.total_inc_vat, 2) AS total,
       ti.amount_paid, coalesce(rf.amount, 0) AS refunded_via_storefront,
       cn.credit_note_number, cn.issue_date AS credited_on, cn.total_inc_vat AS credited,
       ti.amount_paid - coalesce(rf.amount, 0) + cn.total_inc_vat - round(ti.total_inc_vat, 2) AS excess
FROM tax_invoices ti
JOIN credit_notes cn ON cn.invoice_id = ti.id AND cn.team_id = ti.team_id
LEFT JOIN refunded rf ON rf.invoice_id = ti.id AND rf.team_id = ti.team_id
WHERE ti.amount_paid - coalesce(rf.amount, 0) + cn.total_inc_vat > round(ti.total_inc_vat, 2)
ORDER BY excess DESC;
```

After the release the same invoices are `SELECT … FROM tax_invoices WHERE round(total_inc_vat - amount_paid - amount_credited, 2) < 0`.

**B. Before the release: paid amounts the migration reduces.** Each row is an invoice whose `amount_paid` drops by its storefront refunds. `clamped = true` marks a refund larger than the paid amount: afterwards that invoice disagrees with account 1200, and a downgrade would give back too much.

```sql
SELECT ti.team_id, ti.invoice_number, ti.payment_status, round(ti.total_inc_vat, 2) AS total,
       ti.amount_paid, rf.refunds, rf.amount AS refunded,
       greatest(ti.amount_paid - rf.amount, 0) AS amount_paid_after_121,
       rf.amount > ti.amount_paid AS clamped,
       cn.credit_note_number, cn.total_inc_vat AS credited
FROM tax_invoices ti
JOIN refunded rf ON rf.invoice_id = ti.id AND rf.team_id = ti.team_id
LEFT JOIN credit_notes cn ON cn.invoice_id = ti.id AND cn.team_id = ti.team_id
ORDER BY ti.team_id, ti.invoice_number;
```

**C. After the release, and after any rollback: credit-note drift.** It should return no rows; a row is a credit note the previous image wrote after the migration ran. It does not need the CTE. It does not catch refund or status drift (see Consequences).

```sql
SELECT ti.invoice_number, ti.amount_credited, cn.total_inc_vat
FROM tax_invoices ti
LEFT JOIN credit_notes cn ON cn.invoice_id = ti.id AND cn.team_id = ti.team_id
WHERE ti.amount_credited <> coalesce(cn.total_inc_vat, 0);
```
