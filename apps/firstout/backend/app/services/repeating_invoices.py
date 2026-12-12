from __future__ import annotations

import calendar
import datetime
import uuid
from typing import Optional

from sqlalchemy.ext.asyncio import AsyncSession

from app.shop_dates import shop_today
from app.crud.customer import CustomerCRUD
from app.services.party_archive import require_active_customer
from app.crud.repeating_invoice import RepeatingInvoiceCRUD
from app.models.repeating_invoice import RepeatingInvoice, RepeatingInvoiceLine
from app.schemas.invoice import InvoiceCreate, InvoiceLineCreate
from app.schemas.repeating_invoice import (
    RepeatingInvoiceCreate,
    RepeatingInvoiceLineCreate,
    RepeatingInvoiceLineResponse,
    RepeatingInvoiceResponse,
    RepeatingInvoiceRunResponse,
    RepeatingInvoiceUpdate,
)
from app.services.invoices import InvoiceService
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


def advance_month(current: datetime.date, day_of_month: int) -> datetime.date:
    month = current.month + 1
    year = current.year
    if month > 12:
        month -= 12
        year += 1
    last = calendar.monthrange(year, month)[1]
    return datetime.date(year, month, min(day_of_month, last))


class RepeatingInvoiceService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = RepeatingInvoiceCRUD(db)
        self.customer_crud = CustomerCRUD(db)
        self.invoice_service = InvoiceService(db)

    async def list(self) -> list[RepeatingInvoiceResponse]:
        return [self._to_response(row) for row in await self.crud.list_all()]

    async def list_by_ids(self, schedule_ids: list[uuid.UUID]) -> list[RepeatingInvoiceResponse]:
        return [self._to_response(row) for row in await self.crud.list_by_ids(schedule_ids)]

    async def get(self, schedule_id: uuid.UUID) -> RepeatingInvoiceResponse:
        return self._to_response(await self._get_or_404(schedule_id))

    async def create(
        self, data: RepeatingInvoiceCreate, user_id: uuid.UUID
    ) -> RepeatingInvoiceResponse:
        await require_active_customer(self.db, data.customer_id)
        schedule = RepeatingInvoice(
            customer_id=data.customer_id,
            name=data.name,
            day_of_month=data.day_of_month,
            next_date=data.next_date,
            end_date=data.end_date,
            has_issued=False,
            created_by=user_id,
            lines=self._schedule_lines(data.lines),
        )
        async with unit_of_work(self.db):
            await self.crud.add_and_flush(schedule)
        return self._to_response(await self._get_or_404(schedule.id))

    async def update(
        self, schedule_id: uuid.UUID, data: RepeatingInvoiceUpdate
    ) -> RepeatingInvoiceResponse:
        async with unit_of_work(self.db):
            schedule = await self._get_or_404(schedule_id, for_update=True)
            fields_set = data.model_fields_set
            if data.customer_id is not None and data.customer_id != schedule.customer_id:
                await require_active_customer(self.db, data.customer_id)
                schedule.customer_id = data.customer_id
            if "name" in fields_set:
                schedule.name = data.name
            if data.day_of_month is not None:
                schedule.day_of_month = data.day_of_month
            if data.next_date is not None:
                schedule.next_date = data.next_date
            if "end_date" in fields_set:
                schedule.end_date = data.end_date
            if data.lines is not None:
                schedule.lines = self._schedule_lines(data.lines)
            if data.is_active is not None:
                schedule.is_active = data.is_active
        return self._to_response(await self._get_or_404(schedule_id))

    async def delete(self, schedule_id: uuid.UUID) -> None:
        async with unit_of_work(self.db):
            schedule = await self._get_or_404(schedule_id, for_update=True)
            if schedule.has_issued is True:
                raise ConflictError(
                    "This schedule has issued invoices. You can pause it or set an end date."
                )
            if schedule.has_issued is None:
                raise ConflictError(
                    "This schedule predates issue tracking. You can pause it or set an end date."
                )
            await self.db.delete(schedule)

    @staticmethod
    def _schedule_lines(lines: list[RepeatingInvoiceLineCreate]) -> list[RepeatingInvoiceLine]:
        return [
            RepeatingInvoiceLine(
                description=line.description,
                qty=line.qty,
                unit_ex_vat=line.unit_ex_vat,
                sort_order=index,
            )
            for index, line in enumerate(lines)
        ]

    @staticmethod
    def _ended(schedule: RepeatingInvoice, today: datetime.date) -> bool:
        return schedule.end_date is not None and max(schedule.next_date, today) > schedule.end_date

    async def run(
        self,
        schedule_id: uuid.UUID,
        user_id: Optional[uuid.UUID] = None,
        *,
        expected_next_date: Optional[datetime.date] = None,
    ) -> RepeatingInvoiceRunResponse:
        async with unit_of_work(self.db):
            # Legacy callers do not send the date from their screen. Capture the
            # period they observed before waiting on any in-progress run.
            observed_date = expected_next_date or await self.crud.next_date(schedule_id)
            schedule = await self._get_or_404(schedule_id, for_update=True)
            if schedule.next_date != observed_date:
                raise ConflictError(
                    "The next invoice date changed. Refresh the schedule and try again."
                )
            today = shop_today()
            if self._ended(schedule, today):
                raise ValidationError("This repeating invoice schedule has ended.")
            if not schedule.is_active:
                raise ValidationError("Repeating invoice is not active")
            if not schedule.lines:
                raise ValidationError("Repeating invoice has no lines")

            invoice = await self.invoice_service.stage_create(
                InvoiceCreate(
                    customer_id=schedule.customer_id,
                    issue_date=min(schedule.next_date, today),
                    lines=[
                        InvoiceLineCreate(
                            description=line.description,
                            qty=line.qty,
                            unit_ex_vat=line.unit_ex_vat,
                        )
                        for line in schedule.lines
                    ],
                ),
                user_id,
            )
            schedule.next_date = advance_month(schedule.next_date, schedule.day_of_month)
            schedule.has_issued = True
            await self.db.flush()
            await self.db.refresh(invoice)
            result = RepeatingInvoiceRunResponse(
                schedule=self._to_response(schedule),
                invoice=await self.invoice_service.get(invoice.id, user_id),
            )
        return result

    async def _get_or_404(
        self, schedule_id: uuid.UUID, *, for_update: bool = False
    ) -> RepeatingInvoice:
        schedule = await self.crud.get_by_id(schedule_id, for_update=for_update)
        if schedule is None:
            raise NotFoundError("Repeating invoice not found")
        return schedule

    @classmethod
    def _to_response(cls, schedule: RepeatingInvoice) -> RepeatingInvoiceResponse:
        today = shop_today()
        ended = cls._ended(schedule, today)
        next_date = schedule.next_date
        periods_due = 0
        if not ended and schedule.is_active and next_date <= today:
            months = (today.year - next_date.year) * 12 + today.month - next_date.month
            periods_due = months + 1 - int(months > 0 and today.day < schedule.day_of_month)
        return RepeatingInvoiceResponse(
            id=schedule.id,
            customer_id=schedule.customer_id,
            customer_name=schedule.customer.name,
            name=schedule.name,
            day_of_month=schedule.day_of_month,
            next_date=next_date,
            end_date=schedule.end_date,
            is_ended=ended,
            has_issued=schedule.has_issued,
            periods_due=periods_due,
            run_issue_date=min(next_date, today),
            is_active=schedule.is_active,
            created_by=schedule.created_by,
            lines=[
                RepeatingInvoiceLineResponse(
                    id=line.id,
                    description=line.description,
                    qty=line.qty,
                    unit_ex_vat=line.unit_ex_vat,
                    sort_order=line.sort_order,
                )
                for line in schedule.lines
            ],
            created_at=schedule.created_at,
            updated_at=schedule.updated_at,
        )
