from __future__ import annotations

import datetime
import uuid
from typing import Optional

from fastapi import APIRouter, Depends, Query, status

from app.dependencies.auth import (
    get_account_service,
    get_current_user_id,
    require_books_mutate,
)
from app.models.journal import JournalDocumentType
from app.routers.reports import get_books_reports
from app.schemas.account import AccountCreate, AccountOption, AccountResponse, AccountUpdate
from app.schemas.books import AccountLedger
from app.schemas.page import PageParams, get_page_params
from app.services.accounts import AccountService
from app.services.books_reports import BooksReports

accounts_router = APIRouter(prefix="/api/v1/accounts", tags=["accounts"])


@accounts_router.get("", response_model=list[AccountResponse])
async def list_accounts(
    _: uuid.UUID = Depends(get_current_user_id),
    service: AccountService = Depends(get_account_service),
):
    return await service.list()


@accounts_router.get("/options", response_model=list[AccountOption])
async def list_account_options(
    _: uuid.UUID = Depends(get_current_user_id),
    service: AccountService = Depends(get_account_service),
):
    return await service.list_options()


@accounts_router.post("", response_model=AccountResponse, status_code=status.HTTP_201_CREATED)
async def create_account(
    body: AccountCreate,
    _: uuid.UUID = Depends(require_books_mutate),
    service: AccountService = Depends(get_account_service),
):
    return await service.create(body)


@accounts_router.patch("/{account_id}", response_model=AccountResponse)
async def update_account(
    account_id: uuid.UUID,
    body: AccountUpdate,
    _: uuid.UUID = Depends(require_books_mutate),
    service: AccountService = Depends(get_account_service),
):
    return await service.update(account_id, body)


@accounts_router.get("/{account_id}/ledger")
async def account_ledger(
    account_id: uuid.UUID,
    start: datetime.date = Query(alias="from"),
    end: datetime.date = Query(alias="to"),
    source: Optional[list[JournalDocumentType]] = Query(default=None),
    params: PageParams = Depends(get_page_params),
    viewer: uuid.UUID = Depends(get_current_user_id),
    reports: BooksReports = Depends(get_books_reports),
) -> AccountLedger:
    """Postings on one account in date order with opening, running and closing balances.
    Repeat `source` to keep only those document types."""
    return await reports.account_ledger(
        account_id,
        start,
        end,
        viewer,
        q=params.q,
        sources=source,
        limit=params.limit,
        offset=params.offset,
    )
