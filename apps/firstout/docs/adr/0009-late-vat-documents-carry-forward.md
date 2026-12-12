---
status: accepted
date: 2026-12-12
decided-by: Leo
---

# Carry late VAT documents into the next open return

## Context

A VAT201 lock preserves the figures used for filing. Only a separate books
lock prevents posting. A repeating invoice run late can keep its original due
date and fall inside a locked VAT period. Selecting documents by date alone
left the sale out of every return. A credit note could be missed in the same way.

## Decision

Keep accepting documents wherever the books are open. Include an invoice or
credit note missing from its locked period in the earliest later open VAT201
worksheet automatically. List it under its original period, with the original
date and signed amounts. Use the document's own VAT ([ADR 0003](0003-vat-rate-snapshot.md)).
The bookkeeper decides how to file the correction with SARS.

Apply the same rule to purchase VAT on bills and journals. Count each posting
and its linked void separately. A late purchase increases input VAT in field
15 and a late void reduces it, even when the journal date stays in the locked
period. Older locks use the saved purchase list or, where absent, posting time.

## Consequences

Each new lock records the IDs included and the details of late items. An active
lock claims those documents even if their original period reopens. Reopening
before the next return locks puts them back in the original period. For older
locks without IDs, only a creation time after the lock is evidence of lateness.
A transaction already in progress at an old lock can therefore need manual review.

Until a later period opens, show pending items against their locked source.
Keep journal dates intact and show the timing difference in the reconciliation
so that VAT already in the opening balance is counted once. No submission is
sent to SARS.
