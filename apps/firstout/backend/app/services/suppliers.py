from __future__ import annotations

import uuid
from typing import Optional

from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.supplier import SupplierCRUD
from app.models.supplier import Supplier
from app.schemas.supplier import SupplierCreate, SupplierOption, SupplierResponse, SupplierUpdate
from app.schemas.party_archive import PartyArchiveCounts
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


class SupplierService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = SupplierCRUD(db)

    async def list(self, archived: bool = False) -> list[SupplierResponse]:
        suppliers = await self.crud.list_all(archived=archived)
        return [SupplierResponse.model_validate(s) for s in suppliers]

    async def list_by_ids(self, supplier_ids: list[uuid.UUID]) -> list[SupplierResponse]:
        return [
            SupplierResponse.model_validate(s) for s in await self.crud.list_by_ids(supplier_ids)
        ]

    async def get(self, supplier_id: uuid.UUID) -> SupplierResponse:
        supplier = await self.crud.get_by_id(supplier_id)
        if supplier is None:
            raise NotFoundError("Supplier not found")
        return SupplierResponse.model_validate(supplier)

    async def archive_counts(self) -> PartyArchiveCounts:
        active, archived = await self.crud.archive_counts()
        return PartyArchiveCounts(active=active, archived=archived)

    async def list_options(self, archived: Optional[bool]) -> list[SupplierOption]:
        rows = await self.crud.list_options(archived)
        return [SupplierOption(**row._mapping) for row in rows]

    async def set_archived(self, supplier_id: uuid.UUID, is_archived: bool) -> SupplierResponse:
        supplier = await self.crud.get_by_id(supplier_id)
        if supplier is None:
            raise NotFoundError("Supplier not found")
        async with unit_of_work(self.db):
            supplier.is_archived = is_archived
        return await self.get(supplier.id)

    async def create(self, data: SupplierCreate) -> SupplierResponse:
        currency = (data.default_currency or "").strip().upper() or "USD"
        existing = await self.crud.get_by_name_insensitive(data.name)
        if existing is not None:
            raise ConflictError("A supplier with this name already exists")

        supplier = Supplier(
            name=data.name,
            default_currency=currency,
            vat_number=normalize_vat_number(data.vat_number),
            address=(data.address or "").strip() or None,
        )
        await self.crud.add_and_flush(supplier)
        try:
            await self.crud.commit_refresh(supplier)
        except IntegrityError as exc:
            raise ConflictError("A supplier with this name already exists") from exc
        reloaded = await self.crud.get_by_id(supplier.id)
        assert reloaded is not None
        return SupplierResponse.model_validate(reloaded)

    async def update(self, supplier_id: uuid.UUID, data: SupplierUpdate) -> SupplierResponse:
        supplier = await self.crud.get_by_id(supplier_id)
        if supplier is None:
            raise NotFoundError("Supplier not found")
        if supplier.is_archived:
            raise ConflictError("Restore the supplier before editing its account")
        fields = data.model_fields_set
        if "name" in fields:
            if data.name is None or not data.name.strip():
                raise ValidationError("Supplier name is required")
            existing = await self.crud.get_by_name_insensitive(data.name.strip())
            if existing is not None and existing.id != supplier.id:
                raise ConflictError("A supplier with this name already exists")
            supplier.name = data.name.strip()
        if "default_currency" in fields:
            if data.default_currency is None:
                raise ValidationError("Currency cannot be cleared")
            supplier.default_currency = data.default_currency.upper()
        if "vat_number" in fields:
            supplier.vat_number = normalize_vat_number(data.vat_number)
        if "address" in fields:
            supplier.address = (data.address or "").strip() or None
        try:
            await self.crud.commit_refresh(supplier)
        except IntegrityError as exc:
            raise ConflictError("A supplier with this name already exists") from exc
        return await self.get(supplier.id)

    @staticmethod
    def normalize_currency(value: Optional[str]) -> str:
        return (value or "").strip().upper() or "USD"


def require_proforma_currency(document_currency: str, supplier_currency: Optional[str]) -> None:
    document_currency = SupplierService.normalize_currency(document_currency)
    supplier_currency = SupplierService.normalize_currency(supplier_currency)
    if document_currency != supplier_currency:
        raise ValidationError(
            f"Proforma currency {document_currency} does not match supplier currency {supplier_currency}."
        )


def normalize_vat_number(value: Optional[str]) -> Optional[str]:
    """Strip spaces and dashes so '498 765 4321' matches '4987654321'."""
    if value is None:
        return None
    cleaned = "".join(ch for ch in value.upper() if ch.isalnum())
    return cleaned or None
