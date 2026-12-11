from __future__ import annotations

import uuid
from decimal import Decimal
from typing import Optional

from sqlalchemy import Row, select, text
from sqlalchemy.ext.asyncio import AsyncSession
from sqlalchemy.orm import lazyload

from app.models.customer import Customer
from app.models.price_list import PriceList, PriceListItem
from app.models.sku import Sku
from f0rge_core.exceptions import NotFoundError
from f0rge_db.crud import BaseCRUD
from f0rge_db.organisation import tenant_id_ctx


class PriceListCRUD(BaseCRUD):
    def __init__(self, db: AsyncSession) -> None:
        super().__init__(db)

    async def get_by_id(self, price_list_id: uuid.UUID, *, for_update: bool = False) -> PriceList:
        statement = (
            select(PriceList)
            .options(lazyload(PriceList.items))
            .where(PriceList.id == price_list_id)
        )
        if for_update:
            statement = statement.with_for_update().execution_options(populate_existing=True)
        result = await self.db.execute(statement)
        row = result.scalar_one_or_none()
        if row is None:
            raise NotFoundError("Price list not found")
        return row

    async def get_name(self, price_list_id: uuid.UUID) -> Optional[str]:
        result = await self.db.execute(select(PriceList.name).where(PriceList.id == price_list_id))
        return result.scalar_one_or_none()

    async def get_till_policy(self, price_list_id: uuid.UUID) -> tuple[str, bool, bool] | None:
        row = (
            await self.db.execute(
                select(
                    PriceList.name, PriceList.is_archived, PriceList.till_require_listed_price
                ).where(PriceList.id == price_list_id)
            )
        ).one_or_none()
        if row is None:
            return None
        return row.name, row.is_archived, row.till_require_listed_price

    async def has_customer_assignments(self, price_list_id: uuid.UUID) -> bool:
        return (
            await self.db.scalar(
                select(Customer.id).where(Customer.price_list_id == price_list_id).limit(1)
            )
            is not None
        )

    async def get_by_name(self, name: str) -> Optional[PriceList]:
        result = await self.db.execute(select(PriceList).where(PriceList.name == name))
        return result.scalar_one_or_none()

    async def list_all(self, archived: Optional[bool] = None) -> list[PriceList]:
        stmt = select(PriceList).options(lazyload(PriceList.items)).order_by(PriceList.name)
        if archived is not None:
            stmt = stmt.where(PriceList.is_archived.is_(archived))
        result = await self.db.execute(stmt)
        return list(result.scalars().all())

    async def list_options(self) -> list[Row]:
        result = await self.db.execute(
            select(PriceList.id, PriceList.name, PriceList.till_require_listed_price)
            .where(PriceList.is_archived.is_(False))
            .order_by(PriceList.name)
        )
        return list(result.all())

    async def items_by_list_id(self, price_list_ids: list[uuid.UUID]) -> dict[uuid.UUID, list[Row]]:
        """Columns only: one list can price the whole catalogue."""
        items: dict[uuid.UUID, list[Row]] = {}
        for row in await self.db.execute(
            select(
                PriceListItem.price_list_id,
                PriceListItem.sku_id,
                Sku.our_ref,
                PriceListItem.unit_ex_vat,
            )
            .join(Sku, Sku.id == PriceListItem.sku_id)
            .where(PriceListItem.price_list_id.in_(price_list_ids))
        ):
            items.setdefault(row.price_list_id, []).append(row)
        return items

    async def list_by_ids(self, ids: list[uuid.UUID]) -> list[PriceList]:
        return list(
            await self.db.scalars(
                select(PriceList)
                .options(lazyload(PriceList.items))
                .where(PriceList.team_id == tenant_id_ctx.get(), PriceList.id.in_(ids))
            )
        )

    async def workspace_price_digests(self, headers_json: str):
        """One count and SHA-256 per list. The legacy revision hashes the sorted JSON
        response, including SKU references and the below-average-cost flag.
        Escape SKU references the same way as Python json.dumps(ensure_ascii=True).
        """
        return (
            await self.db.execute(
                text("""
            WITH headers AS (
                SELECT * FROM jsonb_to_recordset(CAST(:headers AS jsonb))
                    AS h(id uuid, prefix text, suffix text)
            ), prices AS (
                SELECT p.price_list_id, p.sku_id, p.unit_ex_vat, s.our_ref
                FROM headers h
                JOIN price_list_items p ON p.price_list_id = h.id AND p.team_id = :tenant
                JOIN skus s ON s.id = p.sku_id AND s.team_id = p.team_id
            ), costs AS (
                SELECT sku_id, sum(on_hand * unit_cost_zar) AS value, sum(on_hand) AS qty
                FROM location_stock
                WHERE team_id = :tenant AND on_hand > 0 AND unit_cost_zar IS NOT NULL
                  AND sku_id IN (SELECT sku_id FROM prices)
                GROUP BY sku_id
            ), refs AS MATERIALIZED (
                SELECT sku_id, to_json(our_ref)::text AS ref FROM prices GROUP BY sku_id, our_ref
            ), escaped AS MATERIALIZED (
                SELECT sku_id, CASE WHEN ref COLLATE "C" ~ '[^ -~]' THEN (
                    -- to_json handled quotes and control characters. Python also escapes
                    -- DEL and non-ASCII, using a UTF-16 surrogate pair above U+FFFF.
                    SELECT string_agg(CASE
                        WHEN cp < 127 THEN ch
                        WHEN cp <= 65535 THEN chr(92) || 'u' || lpad(to_hex(cp), 4, '0')
                        ELSE chr(92) || 'u' || to_hex(55296 + ((cp - 65536) >> 10))
                          || chr(92) || 'u' || to_hex(56320 + ((cp - 65536) & 1023))
                        END, '' ORDER BY pos)
                    FROM unnest(string_to_array(ref, NULL)) WITH ORDINALITY AS chars(ch, pos)
                    CROSS JOIN LATERAL (VALUES (ascii(ch))) AS codes(cp)
                ) ELSE ref END AS ref
                FROM refs
            ), lines AS (
                SELECT p.price_list_id, count(*) AS item_count,
                    string_agg(
                        '{"below_average_cost":' ||
                        -- The positive cent price is below the half-up rounded average
                        -- exactly when the weighted value reaches this half-cent boundary.
                        coalesce(c.value >= (p.unit_ex_vat + 0.005) * c.qty, false)::text ||
                        ',"our_ref":' || escaped.ref ||
                        ',"sku_id":"' || p.sku_id::text ||
                        '","unit_ex_vat":"' || trim_scale(p.unit_ex_vat)::text || '"}',
                        ',' ORDER BY p.sku_id
                    ) AS items
                FROM prices p JOIN escaped USING (sku_id) LEFT JOIN costs c USING (sku_id)
                GROUP BY p.price_list_id
            )
            SELECT h.id, coalesce(l.item_count, 0) AS item_count,
                   encode(sha256(convert_to(h.prefix || coalesce(l.items, '') || h.suffix, 'UTF8')), 'hex') AS revision
            FROM headers h LEFT JOIN lines l ON l.price_list_id = h.id
            """),
                {"headers": headers_json, "tenant": tenant_id_ctx.get()},
            )
        ).all()

    async def get_item(
        self,
        price_list_id: uuid.UUID,
        sku_id: uuid.UUID,
    ) -> Optional[PriceListItem]:
        result = await self.db.execute(
            select(PriceListItem).where(
                PriceListItem.price_list_id == price_list_id,
                PriceListItem.sku_id == sku_id,
            )
        )
        return result.scalar_one_or_none()

    async def get_item_price(
        self,
        price_list_id: uuid.UUID,
        sku_id: uuid.UUID,
    ) -> Optional[Decimal]:
        return await self.db.scalar(
            select(PriceListItem.unit_ex_vat).where(
                PriceListItem.price_list_id == price_list_id,
                PriceListItem.sku_id == sku_id,
            )
        )
