from __future__ import annotations

import datetime
import uuid
from decimal import Decimal
from typing import Optional

from fastapi import APIRouter, Depends, File, Form, UploadFile, status

from app.dependencies.auth import (
    get_bank_import_service,
    get_current_user_id,
    require_books_mutate,
)
from app.schemas.bank_import import (
    AutoMatchConfirmRequest,
    AutoMatchConfirmResult,
    AutoMatchPreview,
    BankApplyRuleRequest,
    BankImportLineResponse,
    BankImportMatchRequest,
    BankImportResponse,
    BankImportSummary,
    BankLineExclusionRequest,
    BankLineJournalRequest,
    BankMatchCandidates,
    BankMatchDocumentRequest,
    BankRecodeRequest,
    BankSplitRequest,
    BankStatementBalance,
    BankStatementClosing,
    BankUnmatchedCount,
)
from app.services.bank_imports import BankImportService

bank_imports_router = APIRouter(prefix="/api/v1/bank-imports", tags=["bank-imports"])


@bank_imports_router.get("", response_model=list[BankImportSummary])
async def list_bank_imports(
    _: uuid.UUID = Depends(get_current_user_id),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.list()


@bank_imports_router.post(
    "", response_model=BankImportResponse, status_code=status.HTTP_201_CREATED
)
async def upload_bank_import(
    file: UploadFile = File(...),
    account_id: Optional[uuid.UUID] = Form(None),
    closing_balance_zar: Decimal | None = Form(None, max_digits=14, decimal_places=2),
    closing_date: datetime.date | None = Form(None),
    _: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    content = await file.read()
    filename = file.filename or "import.csv"
    closing = BankStatementClosing(
        closing_date=closing_date, closing_balance_zar=closing_balance_zar
    )
    return await service.create_from_csv(filename, content, account_id, closing)


@bank_imports_router.get("/unmatched-lines", response_model=list[BankImportLineResponse])
async def list_unmatched_lines(
    account_id: Optional[uuid.UUID] = None,
    _: uuid.UUID = Depends(get_current_user_id),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.list_unmatched_lines(account_id)


@bank_imports_router.get("/unmatched-counts", response_model=list[BankUnmatchedCount])
async def list_unmatched_counts(
    _: uuid.UUID = Depends(get_current_user_id),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.unmatched_counts()


@bank_imports_router.get("/statement-balance", response_model=BankStatementBalance | None)
async def get_bank_statement_balance(
    account_id: uuid.UUID,
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.statement_balance(account_id, user_id)


@bank_imports_router.post("/auto-match/preview", response_model=AutoMatchPreview)
async def preview_auto_match(
    account_id: Optional[uuid.UUID] = None,
    _: uuid.UUID = Depends(get_current_user_id),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.auto_match_preview(account_id)


@bank_imports_router.post("/auto-match/confirm", response_model=AutoMatchConfirmResult)
async def confirm_auto_match(
    body: AutoMatchConfirmRequest,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.auto_match_confirm(body, user_id)


@bank_imports_router.get("/{import_id}", response_model=BankImportResponse)
async def get_bank_import(
    import_id: uuid.UUID,
    _: uuid.UUID = Depends(get_current_user_id),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.get(import_id)


@bank_imports_router.delete("/{import_id}", status_code=status.HTTP_204_NO_CONTENT)
async def delete_bank_import(
    import_id: uuid.UUID,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    await service.delete(import_id, user_id)


@bank_imports_router.patch("/{import_id}/statement-closing", status_code=status.HTTP_204_NO_CONTENT)
async def update_bank_statement_closing(
    import_id: uuid.UUID,
    body: BankStatementClosing,
    _: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    await service.update_statement_closing(import_id, body)


@bank_imports_router.patch(
    "/{import_id}/lines/{line_id}/exclusion", status_code=status.HTTP_204_NO_CONTENT
)
async def set_bank_line_exclusion(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    body: BankLineExclusionRequest,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    await service.set_line_exclusion(import_id, line_id, body.excluded, user_id)


@bank_imports_router.post(
    "/{import_id}/lines/{line_id}/match",
    response_model=BankImportLineResponse,
)
async def match_bank_line(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    body: BankImportMatchRequest,
    _: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.match_line(import_id, line_id, body)


@bank_imports_router.get(
    "/{import_id}/lines/{line_id}/match-candidates",
    response_model=BankMatchCandidates,
)
async def list_bank_match_candidates(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    _: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.match_candidates(import_id, line_id)


@bank_imports_router.post(
    "/{import_id}/lines/{line_id}/match-document",
    response_model=BankImportLineResponse,
)
async def match_bank_line_document(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    body: BankMatchDocumentRequest,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.match_document(import_id, line_id, body, user_id)


@bank_imports_router.post(
    "/{import_id}/lines/{line_id}/split",
    response_model=BankImportLineResponse,
)
async def split_bank_line(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    body: BankSplitRequest,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.split_line(import_id, line_id, body, user_id)


@bank_imports_router.post(
    "/{import_id}/lines/{line_id}/apply-rule",
    response_model=BankImportLineResponse,
)
async def apply_bank_rule(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    body: BankApplyRuleRequest,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.apply_rule(import_id, line_id, body, user_id)


@bank_imports_router.post(
    "/{import_id}/lines/{line_id}/journal",
    response_model=BankImportLineResponse,
)
async def create_bank_line_journal(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    body: BankLineJournalRequest,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.create_journal(import_id, line_id, body, user_id)


@bank_imports_router.post(
    "/{import_id}/lines/{line_id}/recode",
    response_model=BankImportLineResponse,
)
async def recode_bank_line(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    body: BankRecodeRequest,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.recode(import_id, line_id, body, user_id)


@bank_imports_router.post(
    "/{import_id}/lines/{line_id}/unmatch",
    response_model=BankImportLineResponse,
)
async def unmatch_bank_line(
    import_id: uuid.UUID,
    line_id: uuid.UUID,
    user_id: uuid.UUID = Depends(require_books_mutate),
    service: BankImportService = Depends(get_bank_import_service),
):
    return await service.unmatch(import_id, line_id, user_id)
