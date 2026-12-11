from __future__ import annotations

import datetime
import uuid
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
from app.models.tax_invoice import TaxInvoice
from app.models.journal import JournalDocumentType, JournalStatus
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
    BankMatchCandidate,
    BankMatchCandidates,
    BankMatchDocumentRequest,
    BankRecodeRequest,
    BankSplitRequest,
    BankUnmatchedCount,
)
from app.schemas.journal import JournalCreate, JournalLineCreate
from app.schemas.payment import PaymentCreate, PaymentResponse
from app.services.bank_match_rank import OpenDocument, rank_documents, unique_auto_match
from app.services.settlement import cents
from app.services.bank_csv import parse_bank_csv
from app.services.chart_of_accounts import CODE_BANK
from app.services.accounts import require_postable_account
from app.services.journals import JournalService
from app.services.books_periods import assert_date_postable
from app.services.payments import PaymentService
from f0rge_core.exceptions import NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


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

    async def list(self) -> list[BankImportSummary]:
        imports = await self.crud.list_all()
        return [self._to_summary(bank_import) for bank_import in imports]

    async def get(self, import_id: uuid.UUID) -> BankImportResponse:
        return await self._to_response(await self._require_import(import_id))

    async def match_candidates(
        self, import_id: uuid.UUID, line_id: uuid.UUID
    ) -> BankMatchCandidates:
        target = await self.line_crud.get_for_matching(import_id, line_id)
        if target is None:
            raise NotFoundError("Bank import line not found")
        line, account_id = target
        if self._is_matched(line):
            raise ValidationError("Line is already matched")
        payments, journals = await self.line_crud.match_candidates(account_id, line.amount_zar)
        return BankMatchCandidates(
            payments=[BankMatchCandidate(**row, amount_zar=line.amount_zar) for row in payments],
            journals=[BankMatchCandidate(**row, amount_zar=line.amount_zar) for row in journals],
        )

    async def create_from_csv(
        self,
        filename: str,
        content: bytes,
        account_id: Optional[uuid.UUID] = None,
    ) -> BankImportResponse:
        parsed_lines = parse_bank_csv(content)
        account = await self._resolve_bank_account(account_id)
        bank_import = BankImport(
            filename=filename,
            line_count=len(parsed_lines),
            account_id=account.id,
        )

        async with unit_of_work(self.db):
            await self.crud.add_and_flush(bank_import)
            for line_data in parsed_lines:
                line = BankImportLine(
                    import_id=bank_import.id,
                    transaction_date=line_data["transaction_date"],  # type: ignore[arg-type]
                    description=line_data["description"],  # type: ignore[arg-type]
                    reference=line_data["reference"],  # type: ignore[arg-type]
                    amount_zar=line_data["amount_zar"],  # type: ignore[arg-type]
                )
                self.db.add(line)
            await self.crud.commit_refresh(bank_import)

        reloaded = await self.crud.get_by_id(bank_import.id)
        assert reloaded is not None
        return await self._to_response(reloaded)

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
            if line.amount_zar == 0:
                raise ValidationError("Bank line amount cannot be zero")

            amount = abs(line.amount_zar)
            zero = Decimal("0")
            if line.amount_zar > 0:
                journal_lines = [
                    JournalLineCreate(
                        account_id=bank_import.account_id, debit_zar=amount, credit_zar=zero
                    ),
                    JournalLineCreate(
                        account_id=rule.target_account_id, debit_zar=zero, credit_zar=amount
                    ),
                ]
            else:
                journal_lines = [
                    JournalLineCreate(
                        account_id=rule.target_account_id, debit_zar=amount, credit_zar=zero
                    ),
                    JournalLineCreate(
                        account_id=bank_import.account_id, debit_zar=zero, credit_zar=amount
                    ),
                ]

            data_to_post = JournalCreate(
                entry_date=line.transaction_date,
                memo=line.description,
                source="bank-rule",
                status=JournalStatus.POSTED,
                lines=journal_lines,
            )
            amounts = await self.journals.validate_create(data_to_post)
            journal = await self.journals.stage_create(data_to_post, None, amounts)
            line.matched_journal_id = journal.id

        reloaded = await self.line_crud.get_by_id(line_id)
        assert reloaded is not None
        return await self._line_to_response(reloaded)

    async def recode(
        self,
        import_id: uuid.UUID,
        line_id: uuid.UUID,
        data: BankRecodeRequest,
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

        async with unit_of_work(self.db):
            counterparties[0].account_id = target.id

        reloaded = await self.line_crud.get_by_id(line_id)
        assert reloaded is not None
        return await self._line_to_response(reloaded)

    async def list_unmatched_lines(
        self, account_id: Optional[uuid.UUID] = None
    ) -> list[BankImportLineResponse]:
        lines = await self.line_crud.list_unmatched(account_id)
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
        payment = await self.payment_crud.get_by_id(payment_id)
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

    async def _resolve_bank_account(self, account_id: Optional[uuid.UUID]) -> Account:
        if account_id is None:
            account = await self.account_crud.get_by_code(CODE_BANK)
            if account is None:
                raise NotFoundError("Account 1100 not found")
        else:
            account = await self.account_crud.get_by_id(account_id)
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
        return line

    async def _to_response(self, bank_import: BankImport) -> BankImportResponse:
        rules = await self.rule_crud.list_active_for_account(bank_import.account_id)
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
        )

    def _to_summary(self, bank_import: BankImport) -> BankImportSummary:
        unmatched_count = sum(1 for line in bank_import.lines if not self._is_matched(line))
        return BankImportSummary(
            id=bank_import.id,
            filename=bank_import.filename,
            line_count=bank_import.line_count,
            matched_count=bank_import.line_count - unmatched_count,
            unmatched_count=unmatched_count,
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

        suggested = await self._suggest_payment(line)
        rule = await self._suggest_rule(line, rules)
        suggestions = await self._document_suggestions(line)
        return BankImportLineResponse(
            id=line.id,
            import_id=line.import_id,
            transaction_date=line.transaction_date,
            description=line.description,
            reference=line.reference,
            amount_zar=line.amount_zar,
            matched_payment_id=line.matched_payment_id,
            matched_journal_id=line.matched_journal_id,
            matched_payment_number=matched_payment_number,
            matched_journal_number=matched_journal.journal_number if matched_journal else None,
            suggested_payment_id=suggested.id if suggested else None,
            suggested_payment_number=suggested.payment_number if suggested else None,
            suggested_rule_id=rule.id if rule else None,
            suggested_rule_pattern=rule.pattern if rule else None,
            suggested_account_code=rule.target_account.code if rule else None,
            suggested_account_name=rule.target_account.name if rule else None,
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
        if self._is_matched(line):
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

    async def _suggest_payment(self, line: BankImportLine) -> Optional[PaymentResponse]:
        if self._is_matched(line):
            return None

        payments = await self.payment_crud.list_all()
        for payment in payments:
            if payment.is_reconciled or payment.voided_at is not None:
                continue
            expected = (
                payment.amount_zar if payment.direction.value == "in" else -payment.amount_zar
            )
            if expected != line.amount_zar:
                continue
            if abs((payment.paid_on - line.transaction_date).days) <= 3:
                return PaymentService._to_response(payment)
        return None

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
            payment = await self._prepare_document_payment(
                line,
                invoice_id=data.invoice_id,
                bill_id=data.bill_id,
                amount=cents(abs(line.amount_zar)),
            )
            await self._stage_reconciliation(line, [payment], user_id)
        return await self._line_to_response(line)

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
        documents = await self.open_documents()
        matches: list[AutoMatchPreviewItem] = []
        for line in lines:
            ranked = rank_documents(
                amount_zar=line.amount_zar,
                transaction_date=line.transaction_date,
                description=line.description,
                reference=line.reference,
                documents=documents,
            )
            chosen = unique_auto_match(ranked)
            if chosen is None:
                continue
            matches.append(self._preview_item(line, chosen))
        return AutoMatchPreview(matches=matches)

    async def auto_match_confirm(
        self,
        data: AutoMatchConfirmRequest,
        user_id: uuid.UUID,
    ) -> AutoMatchConfirmResult:
        planned: list[tuple[BankImportLine, tuple[PaymentCreate, str], AutoMatchPreviewItem]] = []
        selected_line_ids: set[uuid.UUID] = set()
        skipped: list[str] = []
        documents = await self.open_documents()
        async with unit_of_work(self.db):
            locked = {
                line_id: await self.line_crud.get_by_id(line_id, for_update=True)
                for line_id in sorted(set(data.line_ids))
            }
            for line_id in data.line_ids:
                line = locked[line_id]
                if line is None or self._is_matched(line) or line_id in selected_line_ids:
                    skipped.append(f"{line_id} is no longer unmatched")
                    continue
                ranked = rank_documents(
                    amount_zar=line.amount_zar,
                    transaction_date=line.transaction_date,
                    description=line.description,
                    reference=line.reference,
                    documents=documents,
                )
                chosen = unique_auto_match(ranked)
                if chosen is None:
                    skipped.append(f"{line_id} is not an exact reference match")
                    continue
                document = chosen.document
                payment = await self._prepare_document_payment(
                    line,
                    invoice_id=document.document_id if document.kind == "invoice" else None,
                    bill_id=document.document_id if document.kind == "bill" else None,
                    amount=cents(abs(line.amount_zar)),
                )
                planned.append((line, payment, self._preview_item(line, chosen)))
                selected_line_ids.add(line_id)
                documents = [doc for doc in documents if doc.document_id != document.document_id]
            await self._lock_reconciliation_targets(
                invoice_ids={item.document_id for _, _, item in planned if item.kind == "invoice"},
                bill_ids={item.document_id for _, _, item in planned if item.kind == "bill"},
            )
            for _, payment, _ in planned:
                await self.payments.validate_payment(payment[0])
            for line, payment, _ in planned:
                await self._stage_reconciliation(line, [payment], user_id)
        return AutoMatchConfirmResult(applied=[item for _, _, item in planned], skipped=skipped)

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

    async def _prepare_document_payment(
        self,
        line: BankImportLine,
        *,
        invoice_id: Optional[uuid.UUID],
        bill_id: Optional[uuid.UUID],
        amount: Decimal,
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
        if line.amount_zar >= 0:
            raise ValidationError("A supplier bill can only match money out.")
        bill = await self.db.get(Bill, bill_id)
        if bill is None:
            raise NotFoundError("Bill not found")
        pay_amount = amount
        if bill.currency.upper() != "ZAR":
            remaining_zar = cents(bill.amount_zar - bill.amount_paid_zar)
            if amount != remaining_zar:
                raise ValidationError(
                    "A foreign bill can only be matched when the bank line equals the rand still owing."
                )
            pay_amount = cents(bill.amount_foreign - bill.amount_paid_foreign)
        return (
            PaymentCreate(
                direction="out",
                bill_id=bill.id,
                amount=pay_amount,
                currency=bill.currency,
                fx_to_zar=bill.fx_to_zar,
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
        now = datetime.datetime.utcnow()
        for index, (data, number) in enumerate(payments):
            payment = await self.payments.stage_payment(data, user_id)
            if index == 0:
                line.matched_payment = payment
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

    async def _document_suggestions(self, line: BankImportLine) -> list[BankDocumentSuggestion]:
        if self._is_matched(line):
            return []
        ranked = rank_documents(
            amount_zar=line.amount_zar,
            transaction_date=line.transaction_date,
            description=line.description,
            reference=line.reference,
            documents=await self.open_documents(),
        )
        auto = unique_auto_match(ranked)
        return [
            BankDocumentSuggestion(
                kind=item.document.kind,  # type: ignore[arg-type]
                document_id=item.document.document_id,
                document_number=item.document.number,
                contact_name=item.document.contact_name,
                outstanding_zar=item.document.outstanding_zar,
                confidence=item.confidence,
                reason=item.reason,
                auto_match=auto is not None
                and auto.document.document_id == item.document.document_id,
            )
            for item in ranked
        ]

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
    def _preview_item(line: BankImportLine, chosen) -> AutoMatchPreviewItem:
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
