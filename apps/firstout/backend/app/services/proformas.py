from __future__ import annotations

import asyncio
import datetime
import uuid
from typing import Optional

from fastapi import UploadFile
from fastapi.responses import Response
from sqlalchemy.exc import IntegrityError
from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.proforma import ProformaCRUD
from app.crud.supplier import SupplierCRUD
from app.services.party_archive import require_active_supplier
from app.models.proforma import Proforma
from app.schemas.proforma import ProformaOption, ProformaResponse
from app.services.object_storage import save_bytes
from app.services.stored_pdf import serve_stored_pdf
from app.services.suppliers import SupplierService
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError


class ProformaService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = ProformaCRUD(db)
        self.supplier_crud = SupplierCRUD(db)

    async def list(self, archived: Optional[bool] = False) -> list[ProformaResponse]:
        proformas = [
            row
            for row in await self.crud.list_all()
            if archived is None or row.is_archived == archived
        ]
        return [self._to_response(p) for p in proformas]

    async def list_options(self, supplier_id: Optional[uuid.UUID]) -> list[ProformaOption]:
        rows = await self.crud.list_options(supplier_id)
        return [ProformaOption(**row._mapping) for row in rows]

    async def list_by_ids(self, proforma_ids: list[uuid.UUID]) -> list[ProformaResponse]:
        return [self._to_response(p) for p in await self.crud.list_by_ids(proforma_ids)]

    async def set_archived(self, proforma_id: uuid.UUID, is_archived: bool) -> ProformaResponse:
        proforma = await self.crud.get_by_id(proforma_id, for_update=True)
        if proforma is None:
            raise NotFoundError("Proforma not found")
        proforma.is_archived = is_archived
        await self.crud.commit_refresh(proforma)
        return self._to_response(proforma)

    async def get(self, proforma_id: uuid.UUID) -> ProformaResponse:
        proforma = await self.crud.get_by_id(proforma_id)
        if proforma is None:
            raise NotFoundError("Proforma not found")
        return self._to_response(proforma)

    async def create(
        self,
        supplier_id: uuid.UUID,
        invoice_number: str,
        invoice_date: datetime.date,
        currency: Optional[str],
        file: UploadFile,
    ) -> ProformaResponse:
        await require_active_supplier(self.db, supplier_id)

        pdf_bytes = await file.read()
        if not pdf_bytes:
            raise ValidationError("PDF file is required")

        proforma_id = uuid.uuid4()
        relative_path = f"proformas/{proforma_id}.pdf"
        try:
            storage_key = await asyncio.to_thread(save_bytes, relative_path, pdf_bytes)
        except FileExistsError as exc:
            raise ConflictError("Proforma file already exists") from exc

        proforma = Proforma(
            id=proforma_id,
            supplier_id=supplier_id,
            invoice_number=invoice_number,
            invoice_date=invoice_date,
            currency=SupplierService.normalize_currency(currency),
            pdf_storage_key=storage_key,
        )
        await self.crud.add_and_flush(proforma)
        try:
            await self.crud.commit_refresh(proforma)
        except IntegrityError as exc:
            raise ConflictError(
                "A proforma with this invoice number already exists for this supplier"
            ) from exc

        reloaded = await self.crud.get_by_id(proforma.id)
        assert reloaded is not None
        return self._to_response(reloaded)

    async def serve_file(self, proforma_id: uuid.UUID) -> Response:
        proforma = await self.crud.get_by_id(proforma_id)
        if proforma is None:
            raise NotFoundError("Proforma not found")
        return await serve_stored_pdf(
            proforma.pdf_storage_key,
            f"{proforma.invoice_number}.pdf",
            "Proforma file not found",
        )

    @staticmethod
    def _to_response(proforma: Proforma) -> ProformaResponse:
        return ProformaResponse(
            id=proforma.id,
            supplier_id=proforma.supplier_id,
            supplier_name=proforma.supplier.name,
            invoice_number=proforma.invoice_number,
            invoice_date=proforma.invoice_date,
            currency=proforma.currency,
            is_archived=proforma.is_archived,
            pdf_storage_key=proforma.pdf_storage_key,
            created_at=proforma.created_at,
            updated_at=proforma.updated_at,
        )
