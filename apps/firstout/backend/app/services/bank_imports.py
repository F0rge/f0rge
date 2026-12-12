from __future__ import annotations

import datetime
import re
import uuid
from collections import Counter, defaultdict
from collections.abc import Sequence
from dataclasses import dataclass
from decimal import Decimal
from typing import Optional

from sqlalchemy import select
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import selectinload

from app.crud.account import AccountCRUD
from app.crud.bank_import import BankImportCRUD, BankImportLineCRUD
from app.crud.bank_rule import BankRuleCRUD
from app.crud.journal import JournalCRUD
from app.crud.payment import PaymentCRUD
from app.models.account import Account
from app.models.bank_import import BankImport, BankImportLine, BankImportLineAllocation
from app.models.bank_rule import BankRule
from app.models.bill import Bill, BillApprovalStatus
from app.models.books_event import BooksDocumentType, BooksEventAction
from app.models.payment import Payment
from app.models.tax_invoice import TaxInvoice
from app.models.journal import JournalDocumentType, JournalLine, JournalStatus
from app.schemas.bank_import import (
    AutoMatchConfirmRequest,
    AutoMatchConfirmResult,
    AutoMatchPreview,
    AutoMatchPreviewItem,
    BankApplyRuleRequest,
    BankDocumentSuggestion,
    BankImportLineResponse,
    BankImportMatchRequest,
    BankImportResponse,
    BankImportSummary,
    BankLineAllocationResponse,
    BankLineJournalRequest,
    BankMatchCandidate,
    BankMatchCandidates,
    BankMatchDocumentRequest,
    BankRecodeRequest,
    BankSplitRequest,
    BankStatementBalance,
    BankStatementClosing,
    BankUnmatchedCount,
)
from app.schemas.journal import JournalCreate, JournalLineCreate
from app.schemas.payment import PaymentCreate
from app.services.bank_match_rank import (
    OpenDocument,
    RankedMatch,
    rank_documents,
    unique_auto_match,
)
from app.services.settlement import cents, format_money
from app.services.bank_csv import parse_bank_csv
from app.services.chart_of_accounts import (
    CODE_BANK,
    CODE_FX,
    control_account_reason,
    require_bank_coding_account,
)
from app.services.accounts import require_postable_account
from app.services.journals import JournalService, journals_visible_to
from app.services.books_periods import assert_date_postable
from app.services.books_events import BooksEventService
from app.services.payments import PaymentService
from f0rge_core.exceptions import NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


# Journals that only exist because a bank line was coded: unmatching voids them.
JOURNALS_POSTED_BY_MATCH = frozenset({"bank-rule", "bank-line"})


@dataclass(frozen=True)
class PaymentSuggestion:
    payment: Optional[Payment] = None
    referenced: bool = False
    has_nearby_payment: bool = False


class BankImportService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = BankImportCRUD(db)
        self.line_crud = BankImportLineCRUD(db)
        self.payment_crud = PaymentCRUD(db)
        self.payments = PaymentService(db)
        self.account_crud = AccountCRUD(db)
        self.journal_crud = JournalCRUD(db)
        self.rule_crud = BankRuleCRUD(db)
        self.journals = JournalService(db)
        self._payment_candidates: dict[Decimal, list[Payment]] | None = None
        self._payment_reference_counts: Counter[str] = Counter()

    async def list(self) -> list[BankImportSummary]:
        imports = await self.crud.list_all()
        return [self._to_summary(bank_import) for bank_import in imports]

    async def get(self, import_id: uuid.UUID) -> BankImportResponse:
        return await self._to_response(await self._require_import(import_id))

    async def statement_balance(
        self, account_id: uuid.UUID, user_id: uuid.UUID
    ) -> BankStatementBalance | None:
        account = await self._resolve_bank_account(account_id)
        closing = await self.crud.latest_statement_closing(account.id)
        if closing is None:
            return None
        closing_date, closing_balance = closing
        balances = await self.account_crud.get_balances(
            account.id,
            as_of=closing_date,
            journal_scope=await journals_visible_to(self.db, user_id),
        )
        balance = cents(balances.get(account.id, Decimal(0)))
        return BankStatementBalance(
            closing_date=closing_date,
            closing_balance_zar=closing_balance,
            books_balance_zar=balance,
            difference_zar=balance - closing_balance,
        )

    @staticmethod
    def _set_statement_closing(bank_import: BankImport, closing: BankStatementClosing) -> None:
        if (closing.closing_date is None) != (closing.closing_balance_zar is None):
            raise ValidationError("Enter both the closing balance and its date.")
        bank_import.closing_date = closing.closing_date
        bank_import.closing_balance_zar = closing.closing_balance_zar

    async def update_statement_closing(
        self, import_id: uuid.UUID, closing: BankStatementClosing
    ) -> None:
        async with unit_of_work(self.db):
            bank_import = await self.crud.lock_import(import_id)
            if bank_import is None:
                raise NotFoundError("Bank import not found")
            self._set_statement_closing(bank_import, closing)

    async def delete(self, import_id: uuid.UUID, user_id: uuid.UUID) -> None:
        async with unit_of_work(self.db):
            bank_import = await self.crud.lock_import(import_id)
            if bank_import is None:
                raise NotFoundError("Bank import not found")
            matched = await self.crud.lock_and_count_matches(import_id)
            if matched:
                lines = "line is" if matched == 1 else "lines are"
                raise ValidationError(f"Cannot delete this import. {matched} {lines} matched.")
            line_count = bank_import.line_count
            lines = "line" if line_count == 1 else "lines"
            await BooksEventService(self.db).record(
                BooksDocumentType.BANK_IMPORT,
                import_id,
                BooksEventAction.UPDATED,
                actor_user_id=user_id,
                note=f"Deleted bank import {bank_import.filename} ({line_count} {lines}).",
            )
            await self.crud.delete_import(import_id)

    async def set_line_exclusion(
        self, import_id: uuid.UUID, line_id: uuid.UUID, excluded: bool, user_id: uuid.UUID
    ) -> None:
        async with unit_of_work(self.db):
            line = await self.line_crud.get_by_id(line_id, import_id=import_id, for_update=True)
            if line is None:
                raise NotFoundError("Bank import line not found")
            if self._is_matched(line):
                raise ValidationError("Line is already matched")
            if (line.excluded_at is not None) == excluded:
                return
            line.excluded_at = datetime.datetime.now(datetime.timezone.utc) if excluded else None
            note = (
                f"Excluded bank line {line_id}. Not a transaction of this account."
                if excluded
                else f"Restored bank line {line_id}."
            )
            await BooksEventService(self.db).record(
                BooksDocumentType.BANK_IMPORT,
                import_id,
                BooksEventAction.UPDATED,
                actor_user_id=user_id,
                note=note,
            )

    async def match_candidates(
        self, import_id: uuid.UUID, line_id: uuid.UUID
    ) -> BankMatchCandidates:
        target = await self.line_crud.get_for_matching(import_id, line_id)
        if target is None:
            raise NotFoundError("Bank import line not found")
        line, account_id = target
        if self._is_matched(line):
            raise ValidationError("Line is already matched")
        if line.excluded_at is not None:
            raise ValidationError("Restore the excluded line before matching it.")
        payments, journals = await self.line_crud.match_candidates(account_id, line.amount_zar)
        ranked = self._rank_documents(line, await self.open_documents(), limit=None)
        return BankMatchCandidates(
            payments=[BankMatchCandidate(**row, amount_zar=line.amount_zar) for row in payments],
            journals=[BankMatchCandidate(**row, amount_zar=line.amount_zar) for row in journals],
            documents=[self._suggestion(item, auto_match=False) for item in ranked],
        )

    async def create_from_csv(
        self,
        filename: str,
        content: bytes,
        account_id: Optional[uuid.UUID] = None,
        closing: BankStatementClosing | None = None,
    ) -> BankImportResponse:
        parsed_lines = parse_bank_csv(content)
        async with unit_of_work(self.db):
            account = await self._resolve_bank_account(account_id, for_update=True)
            imported = await self.crud.imported_line_counts(
                account.id, {line["transaction_date"] for line in parsed_lines}
            )
            new_lines = []
            for line in parsed_lines:
                date, amount = line["transaction_date"], cents(line["amount_zar"])
                key = (date, amount, line["description"], line["reference"])
                if imported[key] > 0:
                    imported[key] -= 1
                else:
                    new_lines.append(line)
            if not new_lines:
                raise ValidationError("This statement is already imported.")

            bank_import = BankImport(
                filename=filename, line_count=len(new_lines), account_id=account.id
            )
            if closing is not None:
                self._set_statement_closing(bank_import, closing)
            await self.crud.add_and_flush(bank_import)
            self.db.add_all(
                [BankImportLine(import_id=bank_import.id, **line) for line in new_lines]
            )

        reloaded = await self.crud.get_by_id(bank_import.id)
        assert reloaded is not None
        response = await self._to_response(reloaded)
        response.skipped_duplicate_count = len(parsed_lines) - len(new_lines)
        return response

    async def match_line(
        self,
        import_id: uuid.UUID,
        line_id: uuid.UUID,
        data: BankImportMatchRequest,
    ) -> BankImportLineResponse:
        bank_import = await self._require_import(import_id)
        async with unit_of_work(self.db):
            line = await self._lock_unmatched_line(import_id, line_id)
            if data.payment_id is not None:
                await self._match_payment(line, data.payment_id)
            else:
                assert data.journal_id is not None
                await self._match_journal(bank_import, line, data.journal_id)

        reloaded = await self.line_crud.get_by_id(line_id)
        assert reloaded is not None
        return await self._line_to_response(reloaded)

    async def apply_rule(
        self,
        import_id: uuid.UUID,
        line_id: uuid.UUID,
        data: BankApplyRuleRequest,
        user_id: Optional[uuid.UUID] = None,
    ) -> BankImportLineResponse:
        bank_import = await self._require_import(import_id)
        async with unit_of_work(self.db):
            line = await self._lock_unmatched_line(import_id, line_id)
            rule = await self.rule_crud.get_by_id(data.rule_id)
            if rule is None:
                raise NotFoundError("Bank rule not found")
            if not rule.is_active:
                raise ValidationError("Bank rule is not active")
            if rule.bank_account_id != bank_import.account_id:
                raise ValidationError("Bank rule does not belong to this bank account")
            # A rule saved before control accounts were refused stops posting.
            require_bank_coding_account(rule.target_account)
            await self._post_line_journal(
                bank_import, line, rule.target_account_id, line.description, "bank-rule", user_id
            )

        reloaded = await self.line_crud.get_by_id(line_id)
        assert reloaded is not None
        return await self._line_to_response(reloaded)

    async def create_journal(
        self,
        import_id: uuid.UUID,
        line_id: uuid.UUID,
        data: BankLineJournalRequest,
        user_id: uuid.UUID,
    ) -> BankImportLineResponse:
        """Code a line with no document (a bank fee, interest) to one account, as a rule would."""
        bank_import = await self._require_import(import_id)
        async with unit_of_work(self.db):
            line = await self._lock_unmatched_line(import_id, line_id)
            account = await self.account_crud.get_by_id(data.account_id)
            if account is None:
                raise NotFoundError("Account not found")
            require_bank_coding_account(account)
            memo = (data.memo or "").strip() or line.description
            await self._post_line_journal(bank_import, line, account.id, memo, "bank-line", user_id)
        reloaded = await self.line_crud.get_by_id(line_id)
        assert reloaded is not None
        return await self._line_to_response(reloaded)

    async def _post_line_journal(
        self,
        bank_import: BankImport,
        line: BankImportLine,
        account_id: uuid.UUID,
        memo: str,
        source: str,
        user_id: Optional[uuid.UUID],
    ) -> None:
        """Post the whole bank line against one account and match the line to the journal."""
        if line.amount_zar == 0:
            raise ValidationError("Bank line amount cannot be zero")
        if account_id == bank_import.account_id:
            raise ValidationError("Target account cannot be the bank account")
        amount = abs(line.amount_zar)
        zero = Decimal("0")
        bank_side = (amount, zero) if line.amount_zar > 0 else (zero, amount)
        journal_lines = [
            JournalLineCreate(
                account_id=bank_import.account_id, debit_zar=bank_side[0], credit_zar=bank_side[1]
            ),
            JournalLineCreate(
                account_id=account_id, debit_zar=bank_side[1], credit_zar=bank_side[0]
            ),
        ]
        data_to_post = JournalCreate(
            entry_date=line.transaction_date,
            memo=memo,
            source=source,
            status=JournalStatus.POSTED,
            lines=journal_lines,
        )
        amounts = await self.journals.validate_create(data_to_post)
        journal = await self.journals.stage_create(data_to_post, user_id, amounts)
        line.matched_journal_id = journal.id

    async def recode(
        self,
        import_id: uuid.UUID,
        line_id: uuid.UUID,
        data: BankRecodeRequest,
        user_id: uuid.UUID,
    ) -> BankImportLineResponse:
        bank_import = await self._require_import(import_id)
        line = self._require_line(bank_import, line_id)
        if line.matched_payment_id is not None:
            raise ValidationError("Cannot recode a payment match")
        if line.matched_journal_id is None:
            raise ValidationError("Line is not matched to a journal")

        journal = await self.journal_crud.get_entry_by_id(line.matched_journal_id, for_update=True)
        if journal is None:
            raise NotFoundError("Journal not found")
        if journal.document_type != JournalDocumentType.MANUAL:
            raise ValidationError("Line is not matched to a manual journal")
        if journal.status == JournalStatus.VOIDED:
            raise ValidationError("Journal is voided")
        if journal.status != JournalStatus.POSTED:
            raise ValidationError("Journal is not posted")
        await assert_date_postable(self.db, journal.entry_date)

        counterparties = [
            journal_line
            for journal_line in journal.lines
            if journal_line.account_id != bank_import.account_id
        ]
        if len(counterparties) != 1:
            raise ValidationError("Journal must have exactly one non-bank line")

        accounts = await self.account_crud.lock_posting_accounts_by_id(
            {counterparties[0].account_id, data.account_id}
        )
        target = accounts.get(data.account_id)
        if target is None:
            raise NotFoundError("Account not found")
        require_postable_account(target)
        require_postable_account(accounts[counterparties[0].account_id])
        if target.id == bank_import.account_id:
            raise ValidationError("Target account cannot be the bank account")
        require_bank_coding_account(target)

        source = accounts[counterparties[0].account_id]
        if source.id == target.id:
            raise ValidationError(f"The line is already coded to {source.code} {source.name}.")
        # ponytail: the posted line is edited in place (the journal keeps its number and its
        # bank match); the books events below are the record of what it was before.
        note = (
            f"Recoded bank line {line.description[:120]} "
            f"({format_money(line.amount_zar, 'ZAR')}) "
            f"on {journal.journal_number} from {source.code} {source.name} "
            f"to {target.code} {target.name}."
        )
        events = BooksEventService(self.db)
        async with unit_of_work(self.db):
            counterparties[0].account_id = target.id
            for document_type, document_id in (
                (BooksDocumentType.JOURNAL, journal.id),
                (BooksDocumentType.BANK_IMPORT, bank_import.id),
            ):
                await events.record(
                    document_type,
                    document_id,
                    BooksEventAction.UPDATED,
                    actor_user_id=user_id,
                    note=note,
                )

        reloaded = await self.line_crud.get_by_id(line_id)
        assert reloaded is not None
        return await self._line_to_response(reloaded)

    async def unmatch(
        self, import_id: uuid.UUID, line_id: uuid.UUID, user_id: uuid.UUID
    ) -> BankImportLineResponse:
        """Put the books back to where they were before the match.

        A payment or journal the match created is voided through its normal void (the
        ledger reverses and the document is owing again). One that existed before is only
        unlinked and loses its reconciled flag, so it can be matched again or voided by hand.
        """
        bank_import = await self._require_import(import_id)
        async with unit_of_work(self.db):
            line = await self.line_crud.get_by_id(line_id, import_id=import_id, for_update=True)
            if line is None:
                raise NotFoundError("Bank import line not found")
            if not self._is_matched(line):
                raise ValidationError("Line is not matched")
            reason = f"Bank line unmatched: {line.description[:120]}"
            notes: list[str] = []
            # A match that recorded payments lists them as allocations; linking an
            # existing payment never does. Older or linked matches are only unlinked.
            created = sorted({allocation.payment_id for allocation in line.allocations})
            payment_ids = created or (
                [line.matched_payment_id] if line.matched_payment_id is not None else []
            )
            for payment_id in payment_ids:
                payment = await self.payment_crud.get_by_id(payment_id, for_update=True)
                if payment is None:
                    raise NotFoundError("Payment not found")
                payment.is_reconciled = False
                payment.reconciled_at = None
                if created:
                    await self.payments.stage_void(payment, reason, user_id)
                    notes.append(f"voided {payment.payment_number}")
                else:
                    notes.append(
                        f"kept {payment.payment_number} (it existed before the match; "
                        "void it on Payments if it was wrong)"
                    )
            line.allocations.clear()
            line.matched_payment = None
            if line.matched_journal_id is not None:
                journal = await self.journal_crud.get_entry_by_id(
                    line.matched_journal_id, for_update=True
                )
                if journal is None:
                    raise NotFoundError("Journal not found")
                if journal.source in JOURNALS_POSTED_BY_MATCH:
                    await assert_date_postable(self.db, journal.entry_date)
                    await self.journals.stage_reversal(
                        journal, memo=f"Void of {journal.journal_number}"
                    )
                    await BooksEventService(self.db).record(
                        BooksDocumentType.JOURNAL,
                        journal.id,
                        BooksEventAction.VOIDED,
                        actor_user_id=user_id,
                        note=reason,
                    )
                    notes.append(f"voided {journal.journal_number}")
                else:
                    notes.append(f"kept {journal.journal_number}")
                line.matched_journal = None
            await BooksEventService(self.db).record(
                BooksDocumentType.BANK_IMPORT,
                import_id,
                BooksEventAction.UPDATED,
                actor_user_id=user_id,
                note=f"{reason[:200]}; {', '.join(notes)}."[:512],
            )

        reloaded = await self.line_crud.get_by_id(line_id)
        assert reloaded is not None
        rules = await self.rule_crud.list_active_for_account(bank_import.account_id)
        return await self._line_to_response(reloaded, rules=rules)

    async def list_unmatched_lines(
        self, account_id: Optional[uuid.UUID] = None
    ) -> list[BankImportLineResponse]:
        lines = await self.line_crud.list_unmatched(account_id)
        await self._load_payment_candidates(lines)
        rules_cache: dict[uuid.UUID, list[BankRule]] = {}
        responses: list[BankImportLineResponse] = []
        for line in lines:
            aid = line.bank_import.account_id
            if aid not in rules_cache:
                rules_cache[aid] = await self.rule_crud.list_active_for_account(aid)
            responses.append(await self._line_to_response(line, rules=rules_cache[aid]))
        return responses

    async def unmatched_counts(self) -> list[BankUnmatchedCount]:
        accounts = [account for account in await self.account_crud.list_all() if account.is_bank]
        counts = await self.line_crud.unmatched_counts_by_account()
        return [
            BankUnmatchedCount(
                account_id=account.id,
                account_code=account.code,
                account_name=account.name,
                unmatched_count=counts.get(account.id, 0),
            )
            for account in accounts
        ]

    async def _match_payment(self, line: BankImportLine, payment_id: uuid.UUID) -> None:
        payment = await self.payment_crud.get_by_id(payment_id, for_update=True)
        if payment is None:
            raise NotFoundError("Payment not found")
        if payment.voided_at is not None:
            raise ValidationError("Payment is voided")
        if payment.is_reconciled:
            raise ValidationError("Payment is already reconciled")

        expected_amount = (
            payment.amount_zar if payment.direction.value == "in" else -payment.amount_zar
        )
        if line.amount_zar != expected_amount:
            raise ValidationError(
                f"Amount mismatch: bank line {line.amount_zar} vs payment {expected_amount}"
            )

        if not await self._posted_to_statement(line, payment.id):
            raise ValidationError("Payment is not posted to this bank account")

        now = datetime.datetime.utcnow()
        line.matched_payment_id = payment.id
        payment.is_reconciled = True
        payment.reconciled_at = now

    async def _posted_to_statement(self, line: BankImportLine, payment_id: uuid.UUID) -> bool:
        bank_import = await self.db.get(BankImport, line.import_id)
        if bank_import is None:
            raise NotFoundError("Bank import not found")
        return await self.line_crud.payment_posted_to_statement(
            payment_id, bank_import.account_id, line.amount_zar
        )

    async def _match_journal(
        self,
        bank_import: BankImport,
        line: BankImportLine,
        journal_id: uuid.UUID,
    ) -> None:
        target = await self.line_crud.get_journal_match_target(journal_id)
        if target is None:
            raise NotFoundError("Journal not found")
        journal_id, payment_id = target
        if payment_id is not None:
            # Payment voiding acquires the payment lock before changing journals.
            await self._match_payment(line, payment_id)

        if not await self.line_crud.lock_eligible_journal_side(
            journal_id, bank_import.account_id, line.amount_zar
        ):
            raise ValidationError("Journal has no eligible unmatched movement for this bank line")
        if payment_id is None:
            line.matched_journal_id = journal_id

    async def _resolve_bank_account(
        self, account_id: Optional[uuid.UUID], *, for_update: bool = False
    ) -> Account:
        if account_id is None:
            default_account = await self.account_crud.get_by_code(CODE_BANK)
            if default_account is None:
                raise NotFoundError("Account 1100 not found")
            account_id = default_account.id
        # A concurrent upload to the same account must see these committed lines.
        account = await self.account_crud.get_by_id(account_id, for_update=for_update)
        if account is None:
            raise NotFoundError("Account not found")
        if not account.is_bank:
            raise ValidationError("Account is not a bank reconciliation target")
        return account

    async def _require_import(self, import_id: uuid.UUID) -> BankImport:
        bank_import = await self.crud.get_by_id(import_id)
        if bank_import is None:
            raise NotFoundError("Bank import not found")
        return bank_import

    def _require_line(self, bank_import: BankImport, line_id: uuid.UUID) -> BankImportLine:
        line = next((entry for entry in bank_import.lines if entry.id == line_id), None)
        if line is None:
            raise NotFoundError("Bank import line not found")
        return line

    def _require_unmatched_line(
        self, bank_import: BankImport, line_id: uuid.UUID
    ) -> BankImportLine:
        line = self._require_line(bank_import, line_id)
        if self._is_matched(line):
            raise ValidationError("Line is already matched")
        if line.excluded_at is not None:
            raise ValidationError("Restore the excluded line before matching it.")
        return line

    async def _lock_unmatched_line(
        self, import_id: uuid.UUID, line_id: uuid.UUID
    ) -> BankImportLine:
        """Lock and recheck the line within the transaction that will match it."""
        line = await self.line_crud.get_by_id(line_id, import_id=import_id, for_update=True)
        if line is None:
            raise NotFoundError("Bank import line not found")
        if self._is_matched(line):
            raise ValidationError("Line is already matched")
        if line.excluded_at is not None:
            raise ValidationError("Restore the excluded line before matching it.")
        return line

    async def _to_response(self, bank_import: BankImport) -> BankImportResponse:
        rules = await self.rule_crud.list_active_for_account(bank_import.account_id)
        await self._load_payment_candidates(bank_import.lines)
        line_responses = [
            await self._line_to_response(line, rules=rules) for line in bank_import.lines
        ]
        return BankImportResponse(
            id=bank_import.id,
            filename=bank_import.filename,
            line_count=bank_import.line_count,
            account_id=bank_import.account_id,
            account_code=bank_import.account.code,
            account_name=bank_import.account.name,
            lines=line_responses,
            created_at=bank_import.created_at,
            updated_at=bank_import.updated_at,
            closing_balance_zar=bank_import.closing_balance_zar,
            closing_date=bank_import.closing_date,
        )

    def _to_summary(self, bank_import: BankImport) -> BankImportSummary:
        matched_count = sum(self._is_matched(line) for line in bank_import.lines)
        excluded_count = sum(line.excluded_at is not None for line in bank_import.lines)
        return BankImportSummary(
            id=bank_import.id,
            filename=bank_import.filename,
            line_count=bank_import.line_count,
            matched_count=matched_count,
            unmatched_count=bank_import.line_count - matched_count - excluded_count,
            excluded_count=excluded_count,
            account_id=bank_import.account_id,
            account_code=bank_import.account.code,
            account_name=bank_import.account.name,
            created_at=bank_import.created_at,
        )

    async def _line_to_response(
        self,
        line: BankImportLine,
        *,
        rules: Optional[list[BankRule]] = None,
    ) -> BankImportLineResponse:
        matched_payment_number = None
        if line.matched_payment is not None:
            matched_payment_number = line.matched_payment.payment_number
        matched_journal = line.matched_journal if line.matched_journal_id else None

        payment_suggestion = await self._suggest_payment(line)
        suggested = payment_suggestion.payment
        rule = await self._suggest_rule(line, rules)
        suggestions, needs_payment_review = await self._document_suggestions(
            line, payment_suggestion
        )
        return BankImportLineResponse(
            id=line.id,
            import_id=line.import_id,
            transaction_date=line.transaction_date,
            description=line.description,
            reference=line.reference,
            amount_zar=line.amount_zar,
            matched_payment_id=line.matched_payment_id,
            excluded_at=line.excluded_at,
            matched_journal_id=line.matched_journal_id,
            matched_payment_number=matched_payment_number,
            matched_journal_number=matched_journal.journal_number if matched_journal else None,
            match_created=bool(getattr(line, "allocations", None))
            or (matched_journal is not None and matched_journal.source in JOURNALS_POSTED_BY_MATCH),
            suggested_payment_id=suggested.id if suggested else None,
            suggested_payment_number=suggested.payment_number if suggested else None,
            suggested_payment_exact=suggested is not None and payment_suggestion.referenced,
            needs_payment_review=needs_payment_review,
            suggested_rule_id=rule.id if rule else None,
            suggested_rule_pattern=rule.pattern if rule else None,
            suggested_account_code=rule.target_account.code if rule else None,
            suggested_account_name=rule.target_account.name if rule else None,
            suggested_rule_blocked=control_account_reason(rule.target_account) if rule else None,
            document_suggestions=suggestions,
            allocations=[
                BankLineAllocationResponse(
                    payment_id=allocation.payment_id,
                    amount_zar=allocation.amount_zar,
                    document_number=allocation.document_number,
                )
                for allocation in getattr(line, "allocations", []) or []
            ],
        )

    async def _suggest_rule(
        self,
        line: BankImportLine,
        rules: Optional[list[BankRule]],
    ) -> Optional[BankRule]:
        if self._is_matched(line) or line.excluded_at is not None:
            return None
        if rules is None:
            account_id = line.bank_import.account_id if line.bank_import is not None else None
            if account_id is None:
                return None
            rules = await self.rule_crud.list_active_for_account(account_id)
        return self._first_matching_rule(line.description, rules)

    @staticmethod
    def _first_matching_rule(description: str, rules: list[BankRule]) -> Optional[BankRule]:
        haystack = description.lower()
        for rule in rules:
            if rule.pattern.lower() in haystack:
                return rule
        return None

    @staticmethod
    def _payment_reference_tokens(line: BankImportLine) -> set[str]:
        # Payment numbers use alphanumeric prefixes and a hyphen. The same
        # word and hyphen boundaries as has_document_number keep suffixes distinct.
        return {
            token.upper()
            for token in re.findall(r"[\w-]{4,}", f"{line.description} {line.reference or ''}")
        }

    async def _load_payment_candidates(self, lines: Sequence[BankImportLine]) -> None:
        unmatched = [
            line for line in lines if not self._is_matched(line) and line.excluded_at is None
        ]
        tokens = set().union(*(self._payment_reference_tokens(line) for line in unmatched))
        referenced = await self.payment_crud.bank_referenced_numbers(tokens)
        self._payment_reference_counts = Counter(number.strip().upper() for number in referenced)
        candidates: dict[Decimal, list[Payment]] = defaultdict(list)
        for payment in await self.payment_crud.bank_suggestion_candidates(
            {abs(line.amount_zar) for line in unmatched}
        ):
            signed_amount = (
                payment.amount_zar if payment.direction.value == "in" else -payment.amount_zar
            )
            candidates[signed_amount].append(payment)
        self._payment_candidates = candidates

    async def _suggest_payment(self, line: BankImportLine) -> PaymentSuggestion:
        if self._is_matched(line) or line.excluded_at is not None:
            return PaymentSuggestion()
        if self._payment_candidates is None:
            await self._load_payment_candidates([line])
        assert self._payment_candidates is not None
        payments = self._payment_candidates.get(line.amount_zar, ())
        tokens = self._payment_reference_tokens(line)
        reference_count = sum(self._payment_reference_counts[token] for token in tokens)
        if reference_count:
            # A voided, reconciled, ambiguous or wrong-amount reference needs manual
            # review. Falling through to an invoice could book the cash again.
            if reference_count == 1:
                payment = next(
                    (p for p in payments if p.payment_number.strip().upper() in tokens), None
                )
                if payment is not None and await self._posted_to_statement(line, payment.id):
                    return PaymentSuggestion(payment=payment, referenced=True)
            return PaymentSuggestion(referenced=True)
        nearby = [
            payment
            for payment in payments
            if abs((payment.paid_on - line.transaction_date).days) <= 3
            and await self._posted_to_statement(line, payment.id)
        ]
        return PaymentSuggestion(
            payment=nearby[0] if len(nearby) == 1 else None,
            has_nearby_payment=bool(nearby),
        )

    @staticmethod
    def _is_matched(line: BankImportLine) -> bool:
        return line.matched_payment_id is not None or line.matched_journal_id is not None

    async def match_document(
        self,
        import_id: uuid.UUID,
        line_id: uuid.UUID,
        data: BankMatchDocumentRequest,
        user_id: uuid.UUID,
    ) -> BankImportLineResponse:
        bank_import = await self._require_import(import_id)
        async with unit_of_work(self.db):
            line = await self._lock_unmatched_line(bank_import.id, line_id)
            bank_abs = cents(abs(line.amount_zar))
            difference_account = None
            amount = bank_abs
            if data.difference_account_id is not None:
                difference_account = await self._difference_account(
                    bank_import, data.difference_account_id
                )
                amount = await self._outstanding_zar(data.invoice_id, data.bill_id)
            if data.foreign_amount is not None and data.difference_account_id is not None:
                raise ValidationError(
                    "A foreign bill settles at the statement's rate, without a difference."
                )
            payment = await self._prepare_document_payment(
                line,
                invoice_id=data.invoice_id,
                bill_id=data.bill_id,
                amount=amount,
                foreign_amount=data.foreign_amount,
            )
            await self._stage_reconciliation(line, [payment], user_id)
            if difference_account is not None and amount != bank_abs:
                await self._post_bank_difference(
                    line.matched_payment, bank_import.account_id, bank_abs, difference_account
                )
        return await self._line_to_response(line)

    async def _difference_account(self, bank_import: BankImport, account_id: uuid.UUID) -> Account:
        account = await self.account_crud.get_by_id(account_id)
        if account is None:
            raise NotFoundError("Account not found")
        if account.id == bank_import.account_id:
            raise ValidationError("Post the difference to an account other than this bank account.")
        require_bank_coding_account(account)
        return account

    async def _outstanding_zar(
        self, invoice_id: Optional[uuid.UUID], bill_id: Optional[uuid.UUID]
    ) -> Decimal:
        """What settles the document in full, in rand."""
        if invoice_id is not None:
            invoice = await self.db.get(TaxInvoice, invoice_id, with_for_update=True)
            if invoice is None:
                raise NotFoundError("Invoice not found")
            return await self.payments.assert_invoice_owing(invoice)
        bill = await self.db.get(Bill, bill_id, with_for_update=True)
        if bill is None:
            raise NotFoundError("Bill not found")
        if bill.currency.upper() != "ZAR":
            raise ValidationError(
                "A foreign bill settles at the statement's rate, without a difference."
            )
        return cents(bill.amount_foreign - bill.amount_paid_foreign)

    async def _post_bank_difference(
        self,
        payment: Optional[Payment],
        bank_account_id: uuid.UUID,
        bank_abs: Decimal,
        account: Account,
    ) -> None:
        """Make the payment's journal move the bank by the statement amount: the document is
        settled in full and the gap (a fee the bank kept, say) goes to ``account`` in the
        same entry. Voiding the payment reverses every line of it."""
        assert payment is not None
        entries = await self.journal_crud.list_posted_for_document(
            JournalDocumentType.PAYMENT, payment.id
        )
        entry = entries[0]
        bank_line = next(item for item in entry.lines if item.account_id == bank_account_id)
        if bank_line.debit_zar > 0:
            bank_line.debit_zar = bank_abs
        else:
            bank_line.credit_zar = bank_abs
        locked = await self.account_crud.lock_posting_accounts_by_id({account.id})
        require_postable_account(locked[account.id])
        imbalance = sum((item.debit_zar - item.credit_zar for item in entry.lines), Decimal(0))
        await self.journal_crud.add_line(
            JournalLine(
                entry_id=entry.id,
                account_id=account.id,
                debit_zar=max(-imbalance, Decimal(0)),
                credit_zar=max(imbalance, Decimal(0)),
            )
        )

    async def split_line(
        self,
        import_id: uuid.UUID,
        line_id: uuid.UUID,
        data: BankSplitRequest,
        user_id: uuid.UUID,
    ) -> BankImportLineResponse:
        bank_import = await self._require_import(import_id)
        async with unit_of_work(self.db):
            line = await self._lock_unmatched_line(bank_import.id, line_id)
            bank_abs = cents(abs(line.amount_zar))
            total = cents(sum((cents(item.amount) for item in data.allocations), Decimal(0)))
            if total != bank_abs:
                raise ValidationError(f"Split amounts must add up to the bank line of {bank_abs}.")
            money_in = line.amount_zar > 0
            await self._lock_reconciliation_targets(
                invoice_ids={
                    item.invoice_id for item in data.allocations if money_in and item.invoice_id
                },
                bill_ids={
                    item.bill_id for item in data.allocations if not money_in and item.bill_id
                },
            )
            await self._assert_split_fits(data, money_in=money_in)
            payments = []
            for item in data.allocations:
                if money_in and item.invoice_id is None:
                    raise ValidationError("Money in can only be split across customer invoices.")
                if not money_in and item.bill_id is None:
                    raise ValidationError("Money out can only be split across supplier bills.")
                payment = await self._prepare_document_payment(
                    line,
                    invoice_id=item.invoice_id,
                    bill_id=item.bill_id,
                    amount=cents(item.amount),
                )
                await self.payments.validate_payment(payment[0])
                payments.append(payment)
            await self._stage_reconciliation(line, payments, user_id)
        return await self._line_to_response(line)

    async def auto_match_preview(self, account_id: Optional[uuid.UUID] = None) -> AutoMatchPreview:
        lines = await self.line_crud.list_unmatched(account_id)
        await self._load_payment_candidates(lines)
        documents = await self.open_documents()
        matches: list[AutoMatchPreviewItem] = []
        for line in lines:
            chosen = self._auto_match_candidate(line, documents, await self._suggest_payment(line))
            if chosen is not None:
                matches.append(chosen)
        return AutoMatchPreview(matches=matches)

    async def auto_match_confirm(
        self,
        data: AutoMatchConfirmRequest,
        user_id: uuid.UUID,
    ) -> AutoMatchConfirmResult:
        planned: list[tuple[BankImportLine, AutoMatchPreviewItem]] = []
        selected_line_ids: set[uuid.UUID] = set()
        selected_payment_ids: set[uuid.UUID] = set()
        skipped: list[str] = []
        async with unit_of_work(self.db):
            locked = {
                line_id: await self.line_crud.get_by_id(line_id, for_update=True)
                for line_id in sorted(set(data.line_ids))
                if line_id in data.expected_targets
            }
            await self._load_payment_candidates(
                [line for line in locked.values() if line is not None]
            )
            documents = await self.open_documents() if locked else []
            for line_id in data.line_ids:
                expected = data.expected_targets.get(line_id)
                if expected is None:
                    skipped.append(
                        f"{line_id}: A previewed target is required. Refresh the preview."
                    )
                    continue
                line = locked[line_id]
                if (
                    line is None
                    or self._is_matched(line)
                    or line.excluded_at is not None
                    or line_id in selected_line_ids
                ):
                    skipped.append(f"{line_id} is no longer unmatched")
                    continue
                suggestion = await self._suggest_payment(line)
                chosen = self._auto_match_candidate(line, documents, suggestion)
                if chosen is None:
                    if suggestion.has_nearby_payment:
                        skipped.append(
                            f"{line.description}: Match skipped. Manually review the nearby payments."
                        )
                    else:
                        skipped.append(
                            f"{line.description}: The previewed target is no longer eligible."
                        )
                    continue
                if (chosen.kind, chosen.document_id) != (expected.kind, expected.document_id):
                    skipped.append(
                        f"{line.description}: The match target changed. Refresh the preview."
                    )
                    continue
                if chosen.kind == "payment":
                    if chosen.document_id in selected_payment_ids:
                        skipped.append(f"{line_id} references a payment already selected")
                        continue
                    selected_payment_ids.add(chosen.document_id)
                else:
                    documents = [doc for doc in documents if doc.document_id != chosen.document_id]
                planned.append((line, chosen))
                selected_line_ids.add(line_id)
            await self._lock_reconciliation_targets(
                payment_ids=selected_payment_ids,
                invoice_ids={
                    target.document_id for _, target in planned if target.kind == "invoice"
                },
                bill_ids={target.document_id for _, target in planned if target.kind == "bill"},
            )
            payments: dict[uuid.UUID, tuple[PaymentCreate, str]] = {}
            for line, chosen in planned:
                if chosen.kind != "payment":
                    payment_data, document_number = await self._prepare_document_payment(
                        line,
                        invoice_id=chosen.document_id if chosen.kind == "invoice" else None,
                        bill_id=chosen.document_id if chosen.kind == "bill" else None,
                        amount=cents(abs(line.amount_zar)),
                    )
                    await self.payments.validate_payment(payment_data)
                    payments[line.id] = (payment_data, document_number)
            for line, chosen in planned:
                if chosen.kind == "payment":
                    await self._match_payment(line, chosen.document_id)
                else:
                    await self._stage_reconciliation(line, [payments[line.id]], user_id)
        return AutoMatchConfirmResult(applied=[item for _, item in planned], skipped=skipped)

    async def _lock_reconciliation_targets(
        self,
        *,
        invoice_ids: set[uuid.UUID],
        bill_ids: set[uuid.UUID],
        payment_ids: Optional[set[uuid.UUID]] = None,
    ) -> None:
        # Payment voiding takes the payment lock before its invoice or bill lock.
        # Batches follow that order and lock rows by ID within each table.
        for model, ids in ((Payment, payment_ids), (TaxInvoice, invoice_ids), (Bill, bill_ids)):
            if ids:
                await self.db.execute(
                    select(model)
                    .where(model.id.in_(ids))
                    .order_by(model.id)
                    .with_for_update()
                    .execution_options(populate_existing=True)
                )

    def _auto_match_candidate(
        self, line: BankImportLine, documents: list[OpenDocument], suggestion: PaymentSuggestion
    ) -> Optional[AutoMatchPreviewItem]:
        if suggestion.referenced:
            payment = suggestion.payment
            if payment is None:
                return None
            return AutoMatchPreviewItem(
                import_id=line.import_id,
                line_id=line.id,
                transaction_date=line.transaction_date,
                description=line.description,
                amount_zar=line.amount_zar,
                kind="payment",
                document_id=payment.id,
                document_number=payment.payment_number,
                contact_name=PaymentService._to_response(payment).party_name or "",
                confidence=100,
                reason="exact payment number and amount",
            )
        if suggestion.has_nearby_payment:
            return None
        chosen = unique_auto_match(self._rank_documents(line, documents))
        return self._preview_item(line, chosen) if chosen is not None else None

    async def _prepare_document_payment(
        self,
        line: BankImportLine,
        *,
        invoice_id: Optional[uuid.UUID],
        bill_id: Optional[uuid.UUID],
        amount: Decimal,
        foreign_amount: Optional[Decimal] = None,
    ) -> tuple[PaymentCreate, str]:
        if invoice_id is not None:
            if line.amount_zar <= 0:
                raise ValidationError("A customer invoice can only match money in.")
            invoice = await self.db.get(TaxInvoice, invoice_id)
            if invoice is None:
                raise NotFoundError("Invoice not found")
            return (
                PaymentCreate(
                    direction="in",
                    invoice_id=invoice_id,
                    amount=amount,
                    currency="ZAR",
                    paid_on=line.transaction_date,
                ),
                invoice.invoice_number,
            )
        if bill_id is None:
            raise ValidationError("Choose an invoice or a bill.")
        if foreign_amount is not None and invoice_id is not None:
            raise ValidationError("A foreign amount only applies to a foreign bill.")
        if line.amount_zar >= 0:
            raise ValidationError("A supplier bill can only match money out.")
        bill = await self.db.get(Bill, bill_id)
        if bill is None:
            raise NotFoundError("Bill not found")
        pay_amount, fx_to_zar = amount, bill.fx_to_zar
        if bill.currency.upper() != "ZAR":
            # The statement says what the foreign amount cost in rand: book the payment at
            # that rate, so the rate difference goes to 6100 as for a payment recorded by
            # hand. _stage_reconciliation posts any rounding cent the same way.
            pay_amount = cents(
                foreign_amount
                if foreign_amount is not None
                else bill.amount_foreign - bill.amount_paid_foreign
            )
            if pay_amount <= 0:
                raise ValidationError("Bill is already fully paid")
            fx_to_zar = (amount / pay_amount).quantize(Decimal("0.000001"))
        elif foreign_amount is not None:
            raise ValidationError("A foreign amount only applies to a foreign bill.")
        return (
            PaymentCreate(
                direction="out",
                bill_id=bill.id,
                amount=pay_amount,
                currency=bill.currency,
                fx_to_zar=fx_to_zar,
                paid_on=line.transaction_date,
            ),
            bill.bill_number,
        )

    async def _stage_reconciliation(
        self,
        line: BankImportLine,
        payments: list[tuple[PaymentCreate, str]],
        user_id: uuid.UUID,
    ) -> None:
        bank_account_code = await self.db.scalar(
            select(Account.code)
            .join(BankImport, BankImport.account_id == Account.id)
            .where(BankImport.id == line.import_id)
        )
        if bank_account_code is None:
            raise NotFoundError("Bank import account not found")
        bank_account_id = await self.db.scalar(
            select(BankImport.account_id).where(BankImport.id == line.import_id)
        )
        now = datetime.datetime.utcnow()
        for index, (data, number) in enumerate(payments):
            payment = await self.payments.stage_payment(
                data, user_id, bank_account_code=bank_account_code
            )
            if index == 0:
                line.matched_payment = payment
            bank_abs = cents(abs(line.amount_zar))
            if len(payments) == 1 and payment.currency != "ZAR" and payment.amount_zar != bank_abs:
                # The rate is kept to 6 places; the last cent of the bank amount is FX too.
                payment.fx_gain_loss_zar = cents(
                    payment.fx_gain_loss_zar + payment.amount_zar - bank_abs
                )
                payment.amount_zar = bank_abs
                fx = await self.account_crud.get_by_code(CODE_FX)
                if fx is None:
                    raise NotFoundError(f"Account {CODE_FX} not found")
                await self._post_bank_difference(payment, bank_account_id, bank_abs, fx)
            payment.is_reconciled = True
            payment.reconciled_at = now
            line.allocations.append(
                BankImportLineAllocation(
                    payment_id=payment.id,
                    amount_zar=payment.amount_zar,
                    document_number=number,
                )
            )

    async def _assert_split_fits(self, data: BankSplitRequest, *, money_in: bool) -> None:
        totals: dict[uuid.UUID, Decimal] = {}
        for item in data.allocations:
            document_id = item.invoice_id if money_in else item.bill_id
            if document_id is None:
                continue
            totals[document_id] = cents(totals.get(document_id, Decimal(0)) + cents(item.amount))
        for document_id, amount in totals.items():
            if money_in:
                invoice = await self.db.get(TaxInvoice, document_id)
                if invoice is None:
                    raise NotFoundError("Invoice not found")
                remaining = await self.payments.assert_invoice_owing(invoice)
            else:
                bill = await self.db.get(Bill, document_id)
                if bill is None:
                    raise NotFoundError("Bill not found")
                if bill.currency.upper() != "ZAR":
                    raise ValidationError(
                        "Split a foreign bill from the single match, not a split."
                    )
                remaining = cents(bill.amount_foreign - bill.amount_paid_foreign)
            if amount > remaining:
                label = invoice.invoice_number if money_in else bill.bill_number
                raise ValidationError(f"Split is more than the {remaining} still owing on {label}.")

    async def _document_suggestions(
        self, line: BankImportLine, suggestion: PaymentSuggestion
    ) -> tuple[list[BankDocumentSuggestion], bool]:
        if self._is_matched(line) or line.excluded_at is not None:
            return [], False
        ranked = self._rank_documents(line, await self.open_documents())
        auto = unique_auto_match(ranked)
        needs_payment_review = auto is not None and suggestion.has_nearby_payment
        if suggestion.referenced or needs_payment_review:
            auto = None
        suggestions = [
            self._suggestion(
                item,
                auto_match=auto is not None
                and auto.document.document_id == item.document.document_id,
            )
            for item in ranked
        ]
        return suggestions, needs_payment_review

    @staticmethod
    def _suggestion(item: RankedMatch, *, auto_match: bool) -> BankDocumentSuggestion:
        return BankDocumentSuggestion(
            kind=item.document.kind,  # type: ignore[arg-type]
            document_id=item.document.document_id,
            document_number=item.document.number,
            contact_name=item.document.contact_name,
            outstanding_zar=item.document.outstanding_zar,
            confidence=item.confidence,
            reason=item.reason,
            auto_match=auto_match,
            currency=item.document.currency,
            outstanding_foreign=item.document.outstanding_foreign,
            fx_to_zar=item.document.fx_to_zar,
        )

    @staticmethod
    def _rank_documents(
        line: BankImportLine, documents: list[OpenDocument], limit: Optional[int] = 5
    ) -> list[RankedMatch]:
        return rank_documents(
            amount_zar=line.amount_zar,
            transaction_date=line.transaction_date,
            description=line.description,
            reference=line.reference,
            documents=documents,
            limit=limit,
        )

    async def open_documents(self) -> list[OpenDocument]:
        cached = getattr(self, "_open_document_cache", None)
        if cached is not None:
            return cached
        invoices = (
            (
                await self.db.execute(
                    select(TaxInvoice)
                    .options(selectinload(TaxInvoice.customer))
                    .where(TaxInvoice.is_archive.is_(False))
                    .where(TaxInvoice.balance > 0)
                )
            )
            .scalars()
            .all()
        )
        bills = (
            (
                await self.db.execute(
                    select(Bill)
                    .options(selectinload(Bill.supplier))
                    .where(Bill.is_archive.is_(False))
                    # Only approved, active bills can be paid.
                    .where(Bill.approval_status == BillApprovalStatus.APPROVED)
                    .where(Bill.archived_at.is_(None))
                    .where(Bill.amount_zar > Bill.amount_paid_zar)
                )
            )
            .scalars()
            .all()
        )
        documents = [
            OpenDocument(
                kind="invoice",
                document_id=invoice.id,
                number=invoice.invoice_number,
                contact_name=invoice.customer.name,
                outstanding_zar=cents(invoice.balance),
                issue_date=invoice.issue_date,
                currency="ZAR",
                outstanding_foreign=cents(invoice.balance),
                fx_to_zar=Decimal("1"),
            )
            for invoice in invoices
        ]
        documents.extend(
            OpenDocument(
                kind="bill",
                document_id=bill.id,
                number=bill.bill_number,
                contact_name=bill.supplier.name,
                outstanding_zar=cents(bill.amount_zar - bill.amount_paid_zar),
                issue_date=bill.issue_date,
                currency=bill.currency,
                outstanding_foreign=cents(bill.amount_foreign - bill.amount_paid_foreign),
                fx_to_zar=bill.fx_to_zar,
            )
            for bill in bills
        )
        self._open_document_cache = documents
        return documents

    @staticmethod
    def _preview_item(line: BankImportLine, chosen: RankedMatch) -> AutoMatchPreviewItem:
        return AutoMatchPreviewItem(
            import_id=line.import_id,
            line_id=line.id,
            transaction_date=line.transaction_date,
            description=line.description,
            amount_zar=line.amount_zar,
            kind=chosen.document.kind,  # type: ignore[arg-type]
            document_id=chosen.document.document_id,
            document_number=chosen.document.number,
            contact_name=chosen.document.contact_name,
            confidence=chosen.confidence,
            reason=chosen.reason,
        )
