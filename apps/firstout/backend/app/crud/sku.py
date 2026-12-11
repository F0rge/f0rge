from __future__ import annotations

import uuid
from typing import Optional

from sqlalchemy import Row, func, or_, select
from sqlalchemy.ext.asyncio import AsyncSession

from app.models.sku import Sku
from app.models.sku_bom_line import SkuBomLine
from f0rge_db.organisation import tenant_id_ctx
from f0rge_db.crud import BaseCRUD


# What ``services.skus.photo_version`` reads, for queries that select columns.
SKU_PHOTO_KEY_COLUMNS = (
    Sku.photo_storage_key,
    Sku.gallery_photo_keys,
    Sku.setting_photo_storage_key,
    Sku.detail_photo_storage_key,
    Sku.second_detail_photo_storage_key,
)


def escape_like(value: str) -> str:
    return value.replace("\\", "\\\\").replace("%", "\\%").replace("_", "\\_")


class SkuCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(self, sku_id: uuid.UUID) -> Optional[Sku]:
        return (
            await self.db.execute(
                select(Sku).where(Sku.id == sku_id, Sku.team_id == tenant_id_ctx.get())
            )
        ).scalar_one_or_none()

    async def photo_keys(self, sku_id: uuid.UUID) -> Optional[Row]:
        return (
            await self.db.execute(
                select(*SKU_PHOTO_KEY_COLUMNS).where(
                    Sku.id == sku_id, Sku.team_id == tenant_id_ctx.get()
                )
            )
        ).one_or_none()

    async def list_by_ids(self, sku_ids: list[uuid.UUID]) -> list[Sku]:
        result = await self.db.execute(
            select(Sku).where(Sku.id.in_(sku_ids), Sku.team_id == tenant_id_ctx.get())
        )
        return list(result.scalars().all())

    async def list_all(
        self,
        category: Optional[str] = None,
        q: Optional[str] = None,
        preferred_supplier_id: Optional[uuid.UUID] = None,
        lifecycle: str = "active",
    ) -> list[Sku]:
        rows, _total = await self.list_filtered(
            category=category,
            q=q,
            preferred_supplier_id=preferred_supplier_id,
            limit=None,
            lifecycle=lifecycle,
        )
        return rows

    async def list_filtered(
        self,
        *,
        category: Optional[str] = None,
        q: Optional[str] = None,
        preferred_supplier_id: Optional[uuid.UUID] = None,
        lifecycle: str = "active",
        limit: Optional[int] = None,
        offset: int = 0,
    ) -> tuple[list[Sku], int]:
        filters = self._filters(category, q, preferred_supplier_id, lifecycle)
        count_stmt = select(func.count()).select_from(Sku)
        if filters:
            count_stmt = count_stmt.where(*filters)
        total = int(await self.db.scalar(count_stmt) or 0)
        stmt = select(Sku)
        if filters:
            stmt = stmt.where(*filters)
        stmt = stmt.order_by(Sku.our_ref, Sku.id)
        if limit is not None:
            stmt = stmt.limit(limit).offset(offset)
        result = await self.db.execute(stmt)
        return list(result.scalars().all()), total

    async def list_labels(self, q: Optional[str], limit: Optional[int]) -> list[Row]:
        stmt = select(Sku.id, Sku.our_ref, Sku.name).where(*self._filters(None, None))
        if q:
            label = Sku.our_ref + " — " + Sku.name
            stmt = stmt.where(label.ilike(f"%{escape_like(q)}%", escape="\\"))
        stmt = stmt.order_by(Sku.our_ref, Sku.id).limit(limit)
        return list((await self.db.execute(stmt)).all())

    async def list_options(self, lifecycle: str, our_barcode: Optional[str] = None) -> list[Row]:
        """Picker columns only, in ``list_filtered``'s order: no ORM objects, every till loads it."""
        filters = self._filters(None, None, lifecycle=lifecycle)
        if our_barcode is not None:
            filters.append(Sku.our_barcode == our_barcode)
        kits = select(SkuBomLine.parent_sku_id).where(SkuBomLine.team_id == tenant_id_ctx.get())
        result = await self.db.execute(
            select(
                Sku.id,
                Sku.our_ref,
                Sku.our_barcode,
                Sku.name,
                Sku.fabric,
                Sku.category,
                Sku.supplier_ref,
                Sku.preferred_supplier_id,
                Sku.is_archived,
                Sku.is_sellable,
                Sku.id.in_(kits).label("is_kit"),
                Sku.till_no_stock_required,
                Sku.exclude_from_commission,
                Sku.sell_multiple,
                Sku.min_sell_qty,
                Sku.stockist_ex_vat,
                Sku.wholesale_ex_vat,
                Sku.decorator_ex_vat,
                Sku.retail_ex_vat,
                *SKU_PHOTO_KEY_COLUMNS,
            )
            .where(*filters)
            .order_by(Sku.our_ref, Sku.id)
        )
        return list(result.all())

    async def list_categories(self, lifecycle: str = "active") -> list[str]:
        result = await self.db.execute(
            select(Sku.category)
            .where(Sku.category.is_not(None), *self._filters(None, None, lifecycle=lifecycle))
            .distinct()
        )
        values: set[str] = set()
        for category in result.scalars().all():
            if category is None:
                continue
            cleaned = category.strip()
            if cleaned:
                values.add(cleaned)
        return sorted(values, key=str.casefold)

    def _filters(
        self,
        category: Optional[str],
        q: Optional[str],
        preferred_supplier_id: Optional[uuid.UUID] = None,
        lifecycle: str = "active",
    ) -> list:
        filters = [Sku.team_id == tenant_id_ctx.get()]
        if lifecycle != "all":
            filters.append(Sku.is_archived.is_(lifecycle == "archived"))
        if preferred_supplier_id is not None:
            filters.append(Sku.preferred_supplier_id == preferred_supplier_id)
        if category is not None:
            filters.append(func.lower(Sku.category) == category.lower())
        if q:
            pattern = f"%{escape_like(q)}%"
            filters.append(
                or_(
                    Sku.name.ilike(pattern, escape="\\"),
                    Sku.our_ref.ilike(pattern, escape="\\"),
                    Sku.our_barcode.ilike(pattern, escape="\\"),
                )
            )
        return filters

    async def get_by_design_fabric_insensitive(
        self,
        design: str,
        fabric: str,
        exclude_id: Optional[uuid.UUID] = None,
    ) -> Optional[Sku]:
        stmt = select(Sku).where(
            func.lower(Sku.design) == design.lower(),
            func.lower(Sku.fabric) == fabric.lower(),
        )
        if exclude_id is not None:
            stmt = stmt.where(Sku.id != exclude_id)
        return (await self.db.execute(stmt)).scalar_one_or_none()

    async def get_by_our_ref(
        self,
        our_ref: str,
        exclude_id: Optional[uuid.UUID] = None,
    ) -> Optional[Sku]:
        stmt = select(Sku).where(Sku.our_ref == our_ref)
        if exclude_id is not None:
            stmt = stmt.where(Sku.id != exclude_id)
        return (await self.db.execute(stmt)).scalar_one_or_none()

    async def get_by_our_barcode(
        self,
        our_barcode: str,
        exclude_id: Optional[uuid.UUID] = None,
    ) -> Optional[Sku]:
        stmt = select(Sku).where(Sku.our_barcode == our_barcode)
        if exclude_id is not None:
            stmt = stmt.where(Sku.id != exclude_id)
        return (await self.db.execute(stmt)).scalar_one_or_none()
