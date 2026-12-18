from __future__ import annotations

import asyncio
import datetime
import uuid
from decimal import Decimal
from io import BytesIO
from pathlib import Path
from typing import Optional

from fastapi import UploadFile
from sqlalchemy import func, select
from sqlalchemy.ext.asyncio import AsyncSession

from app.shop_dates import shop_today
from app.config import settings
from app.crud.bill import BillCRUD
from app.crud.location import LocationCRUD
from app.crud.proforma import ProformaCRUD
from app.crud.sku import SkuCRUD
from app.crud.supplier import SupplierCRUD
from app.crud.user import UserCRUD
from app.models.customer import Customer
from app.models.layby import Layby
from app.models.location import Location
from app.models.purchase_order import LandingBill
from app.models.sku import Sku
from app.models.tax_invoice import InvoiceLine
from app.models.user import User
from app.schemas.bank_import import BankImportMatchRequest
from app.schemas.bill import BillCreate, BillLineCreate
from app.schemas.customer_crm import CustomerCrmCreate
from app.schemas.invoice import InvoiceCreate, InvoiceLineCreate
from app.schemas.layby import LaybyCreate, LaybyLineCreate, LaybyPreviewRequest
from app.schemas.payment import PaymentCreate
from app.schemas.purchase_order import PoLineCreate, PurchaseOrderCreate, ReceiveRequest
from app.schemas.sku import SkuCreate, SkuUpdate
from app.schemas.supplier import SupplierCreate
from app.schemas.till import TillSaleCreate, TillSaleLineCreate
from app.schemas.transfer import (
    TransferCreate,
    TransferLineCreate,
    TransferReceive,
    TransferReceiveLine,
)
from app.services.bank_imports import BankImportService
from app.services.bills import BillService
from app.services.customers_crm import CustomersCrmService
from app.services.invoices import InvoiceService
from app.services.laybys import LaybysService
from app.services.locations import LocationSeedService
from app.services.payments import PaymentService
from app.services.object_storage import overwrite_bytes, read_bytes
from app.services.placeholder_pdf import PLACEHOLDER_PDF, is_openable_pdf
from app.services.proformas import ProformaService
from app.services.purchase_orders import PurchaseOrderService
from app.services.sku_classification import seed_categories
from app.services.skus import SkuService
from app.services.suppliers import SupplierService
from app.services.till_orchestrator import TillOrchestrator
from app.services.transfers import TransferService
from f0rge_core.exceptions import NotFoundError

MINIMAL_PDF = PLACEHOLDER_PDF

PLAYGROUND_SUPPLIER_NAME = "Playground Imports"
# Every category the playground packs use; seeded before their SKUs are written.
PLAYGROUND_CATEGORIES = ("Seating", "Tables", "Storage", "Decor", "Outdoor")
MARKER_SKU_REF = "PG-TABLE"
CHAIR_SKU_REF = "PG-CHAIR"
PACK_MARKER_REF = "PG-SOFA"
SOFA_PACK_MARKER_REF = "VEL-SOFA-LONDON"
MINOTTI_SUPPLIER_NAME = "Minotti Agency JHB"
VEL_BILL_SUPPLIER_REF = "VEL-MINOTTI-001"
VEL_TRADE_INVOICE_LINE = "Milano L-shape natural linen — trade specification"
VEL_LAYBY_NOTES = "VEL catalogue London sofa layby"
PROFORMA_INVOICE_NUMBER = "PF-PLAY-001"
PLAYGROUND_CUSTOMER_NAME = "Playground Customer"
FX_BILL_SUPPLIER_REF = "PG-FX-001"

PLAYGROUND_PHOTOS_DIR = Path(__file__).resolve().parent.parent.parent / "data" / "playground_photos"


def _pdf_upload(filename: str) -> UploadFile:
    return UploadFile(file=BytesIO(MINIMAL_PDF), filename=filename)


class PlaygroundSeedService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.supplier_crud = SupplierCRUD(db)
        self.sku_crud = SkuCRUD(db)
        self.location_crud = LocationCRUD(db)
        self.user_crud = UserCRUD(db)

    async def seed_if_enabled(self) -> None:
        if not settings.seed_playground:
            return
        if not await self._already_seeded():
            await self._seed()
        await self._repair_stub_pdfs()
        await self._seed_demo_pack()
        await self._seed_sofa_catalog_pack()
        from app.services.playground_bi_pack import seed_bi_pack

        await seed_bi_pack(self)

    async def _already_seeded(self) -> bool:
        if await self.supplier_crud.get_by_name_insensitive(PLAYGROUND_SUPPLIER_NAME) is not None:
            return True
        if await self.sku_crud.get_by_our_ref(MARKER_SKU_REF) is not None:
            return True
        return False

    async def _overwrite_if_stub(self, storage_key: Optional[str], pdf: bytes) -> None:
        if not storage_key:
            return
        try:
            data = await asyncio.to_thread(read_bytes, storage_key)
        except FileNotFoundError:
            return
        if is_openable_pdf(data):
            return
        await asyncio.to_thread(overwrite_bytes, storage_key, pdf)

    async def _repair_stub_pdfs(self) -> None:
        pdf = PLACEHOLDER_PDF
        for proforma in await ProformaCRUD(self.db).list_all():
            await self._overwrite_if_stub(proforma.pdf_storage_key, pdf)
        landing = await self.db.execute(select(LandingBill))
        for bill in landing.scalars().all():
            await self._overwrite_if_stub(bill.pdf_storage_key, pdf)
        for bill in await BillCRUD(self.db).list_all():
            await self._overwrite_if_stub(bill.pdf_storage_key, pdf)

    async def _seed(self) -> None:
        owner = await self._owner()

        today = shop_today()
        await self._ensure_transaction()
        supplier_service = SupplierService(self.db)
        sku_service = SkuService(self.db)
        proforma_service = ProformaService(self.db)
        po_service = PurchaseOrderService(self.db)
        transfer_service = TransferService(self.db)
        contact_service = CustomersCrmService(self.db)
        invoice_service = InvoiceService(self.db)
        till_orchestrator = TillOrchestrator(self.db)
        bill_service = BillService(self.db)
        payment_service = PaymentService(self.db)
        bank_import_service = BankImportService(self.db)

        supplier = await supplier_service.create(
            SupplierCreate(name=PLAYGROUND_SUPPLIER_NAME, default_currency="ZAR")
        )

        table_sku = await sku_service.create(
            SkuCreate(
                our_ref=MARKER_SKU_REF,
                our_barcode="PG-TABLE-1",
                name="Playground dining table",
                design="Playground table design",
                fabric="Playground oak",
            ),
            owner.id,
        )
        await sku_service.update(
            table_sku.id,
            SkuUpdate(retail_ex_vat=Decimal("10000.00"), wholesale_ex_vat=Decimal("7000.00")),
        )

        chair_sku = await sku_service.create(
            SkuCreate(
                our_ref=CHAIR_SKU_REF,
                our_barcode="PG-CHAIR-1",
                name="Playground dining chair",
                design="Playground chair design",
                fabric="Playground fabric",
            ),
            owner.id,
        )
        await sku_service.update(
            chair_sku.id,
            SkuUpdate(retail_ex_vat=Decimal("2000.00"), wholesale_ex_vat=Decimal("1400.00")),
        )

        proforma = await proforma_service.create(
            supplier_id=supplier.id,
            invoice_number=PROFORMA_INVOICE_NUMBER,
            invoice_date=today,
            currency="ZAR",
            file=_pdf_upload("playground-proforma.pdf"),
        )

        po = await po_service.create(
            PurchaseOrderCreate(
                supplier_id=supplier.id,
                proforma_id=proforma.id,
                lines=[
                    PoLineCreate(
                        sku_id=table_sku.id,
                        qty=2,
                        factory_unit_amount=Decimal("400.00"),
                    ),
                    PoLineCreate(
                        sku_id=chair_sku.id,
                        qty=2,
                        factory_unit_amount=Decimal("80.00"),
                    ),
                ],
            ),
            owner.id,
        )

        await po_service.mark_on_water(po.id)

        await po_service.land(
            po_id=po.id,
            user_id=owner.id,
            fx_to_zar=Decimal("1.00"),
            factory_invoice_number="PG-FACTORY-001",
            factory_amount=Decimal("960.00"),
            factory_currency="ZAR",
            factory_file=_pdf_upload("factory.pdf"),
            freight_invoice_number="PG-FREIGHT-001",
            freight_amount=Decimal("200.00"),
            freight_currency="ZAR",
            freight_file=_pdf_upload("freight.pdf"),
            clearance_invoice_number="PG-CLEARANCE-001",
            clearance_amount=Decimal("100.00"),
            clearance_currency="ZAR",
            clearance_file=_pdf_upload("clearance.pdf"),
        )

        kramerville, bedfordview = await self._locations()

        await po_service.receive(
            ReceiveRequest(purchase_order_id=po.id, location_id=kramerville.id),
            user_id=owner.id,
        )

        await self._ensure_transaction()
        draft = await transfer_service.create(
            TransferCreate(
                from_location_id=kramerville.id,
                to_location_id=bedfordview.id,
                lines=[TransferLineCreate(sku_id=table_sku.id, qty=1)],
            ),
            owner.id,
        )
        await self._ensure_transaction()
        dispatched = await transfer_service.dispatch(draft.id, owner.id)
        await self._ensure_transaction()
        await transfer_service.receive(
            dispatched.id,
            TransferReceive(
                lines=[
                    TransferReceiveLine(
                        line_id=line.id,
                        qty_received=line.qty_dispatched,
                    )
                    for line in dispatched.lines
                ]
            ),
            owner.id,
        )

        # Services that nest commit_refresh inside unit_of_work need an
        # already-open transaction. A prior unit_of_work commit leaves none.
        await self._ensure_transaction()
        customer = await contact_service.create(CustomerCrmCreate(name=PLAYGROUND_CUSTOMER_NAME))
        await self._ensure_transaction()
        invoice = await invoice_service.create(
            InvoiceCreate(
                customer_id=customer.id,
                issue_date=today,
                lines=[
                    InvoiceLineCreate(
                        description="Playground dining chair",
                        qty=1,
                        unit_ex_vat=Decimal("2000.00"),
                    )
                ],
            )
        )

        await self._ensure_transaction()
        invoice_payment = await payment_service.create(
            PaymentCreate(
                direction="in",
                invoice_id=invoice.id,
                amount=invoice.total_inc_vat,
                currency="ZAR",
                paid_on=today,
            )
        )

        await self._ensure_transaction()
        await till_orchestrator.create_sale(
            TillSaleCreate(
                location_id=bedfordview.id,
                lines=[TillSaleLineCreate(sku_id=table_sku.id, qty=1)],
                tender="cash",
            )
        )

        await self._ensure_transaction()
        fx_bill = await bill_service.create(
            BillCreate(
                supplier_id=supplier.id,
                supplier_ref=FX_BILL_SUPPLIER_REF,
                issue_date=today,
                currency="USD",
                fx_to_zar=Decimal("18.50"),
                lines=[
                    BillLineCreate(
                        description="Playground FX freight",
                        qty=1,
                        unit_amount=Decimal("100.00"),
                    )
                ],
            )
        )

        await self._ensure_transaction()
        bill_payment = await payment_service.create(
            PaymentCreate(
                direction="out",
                bill_id=fx_bill.id,
                amount=fx_bill.amount_foreign,
                currency="USD",
                fx_to_zar=Decimal("18.50"),
                paid_on=today,
            )
        )

        await self._ensure_transaction()
        csv_content = (
            "Date,Description,Reference,Amount\n"
            f"{today.isoformat()},Customer payment playground,REF-PG-INV,{invoice_payment.amount_zar}\n"
            f"{today.isoformat()},Supplier payment playground,REF-PG-BILL,-{bill_payment.amount_zar}\n"
            f"{today.isoformat()},Unmatched deposit,REF-PG-UNMATCHED,500.00\n"
        ).encode()
        bank_import = await bank_import_service.create_from_csv("playground-bank.csv", csv_content)

        invoice_line = next(
            line for line in bank_import.lines if line.amount_zar == invoice_payment.amount_zar
        )
        bill_line = next(
            line for line in bank_import.lines if line.amount_zar == -bill_payment.amount_zar
        )
        await self._ensure_transaction()
        await bank_import_service.match_line(
            bank_import.id,
            invoice_line.id,
            BankImportMatchRequest(payment_id=invoice_payment.id),
        )
        await bank_import_service.match_line(
            bank_import.id,
            bill_line.id,
            BankImportMatchRequest(payment_id=bill_payment.id),
        )

    async def _seed_demo_pack(self) -> None:
        if await self.sku_crud.get_by_our_ref(PACK_MARKER_REF) is not None:
            return

        owner = await self._owner()

        _, bedfordview = await self._locations()
        today = shop_today()

        await self._ensure_transaction()
        sku_service = SkuService(self.db)
        crm = CustomersCrmService(self.db)
        laybys = LaybysService(self.db)
        invoice_service = InvoiceService(self.db)
        await seed_categories(self.db, PLAYGROUND_CATEGORIES)

        table = await self.sku_crud.get_by_our_ref(MARKER_SKU_REF)
        if table is not None:
            await sku_service.update(table.id, SkuUpdate(category="Tables"))
        chair = await self.sku_crud.get_by_our_ref(CHAIR_SKU_REF)
        if chair is not None:
            await sku_service.update(chair.id, SkuUpdate(category="Seating"))

        skus = await self._create_opening_skus(sku_service, owner.id, "demo_skus.csv")

        await self._ensure_transaction()
        naledi = await crm.create(
            CustomerCrmCreate(
                name="Naledi Mokoena",
                email="naledi@example.com",
                phone="0820001001",
                customer_type="retail",
                price_tier="standard",
            )
        )
        await self._ensure_transaction()
        pieter = await crm.create(
            CustomerCrmCreate(
                name="Pieter van Wyk",
                email="pieter@example.com",
                phone="0820001002",
                customer_type="retail",
                price_tier="standard",
            )
        )
        await self._ensure_transaction()
        studio = await crm.create(
            CustomerCrmCreate(
                name="Studio K Interiors",
                email="accounts@studiok.example.com",
                phone="0110001003",
                customer_type="trade",
                price_tier="trade",
                vat_number="4123456789",
            )
        )
        await self._ensure_transaction()
        thandi = await crm.create(
            CustomerCrmCreate(
                name="Thandi Dlamini",
                email="thandi@example.com",
                phone="0820001004",
                customer_type="retail",
                price_tier="standard",
            )
        )

        # Paid in full: the deposit is the layby total at the trade customer's price.
        ottoman_total = (
            await laybys.preview(
                LaybyPreviewRequest(
                    customer_id=studio.id,
                    lines=[LaybyLineCreate(sku_id=skus["PG-OTTOMAN"].id, qty=1)],
                ),
                owner.id,
            )
        ).total_inc_vat

        await self._ensure_transaction()
        await laybys.create(
            LaybyCreate(
                customer_id=naledi.id,
                location_id=bedfordview.id,
                due_date=today + datetime.timedelta(days=90),
                hold_stock=True,
                deposit_amount=Decimal("2000.00"),
                tender="cash",
                lines=[LaybyLineCreate(sku_id=skus[PACK_MARKER_REF].id, qty=1)],
                notes="Playground open sofa layby",
            ),
            owner.id,
        )
        await self._ensure_transaction()
        await laybys.create(
            LaybyCreate(
                customer_id=pieter.id,
                location_id=bedfordview.id,
                due_date=today - datetime.timedelta(days=14),
                hold_stock=True,
                deposit_amount=Decimal("1000.00"),
                tender="card",
                lines=[LaybyLineCreate(sku_id=skus["PG-ARMCHAIR"].id, qty=1)],
                notes="Playground overdue armchair layby",
            ),
            owner.id,
        )
        await self._ensure_transaction()
        await laybys.create(
            LaybyCreate(
                customer_id=studio.id,
                location_id=bedfordview.id,
                due_date=today + datetime.timedelta(days=21),
                hold_stock=True,
                deposit_amount=ottoman_total,
                tender="cash",
                lines=[LaybyLineCreate(sku_id=skus["PG-OTTOMAN"].id, qty=1)],
                notes="Playground ready ottoman layby",
            ),
            owner.id,
        )
        await self._ensure_transaction()
        await laybys.create(
            LaybyCreate(
                customer_id=thandi.id,
                location_id=bedfordview.id,
                due_date=today + datetime.timedelta(days=60),
                hold_stock=False,
                deposit_amount=Decimal("1500.00"),
                tender="card",
                lines=[LaybyLineCreate(sku_id=skus[PACK_MARKER_REF].id, qty=1)],
                notes="Playground unheld sofa layby",
            ),
            owner.id,
        )

        await self._ensure_transaction()
        await invoice_service.create(
            InvoiceCreate(
                customer_id=studio.id,
                issue_date=today,
                lines=[
                    InvoiceLineCreate(
                        description="Playground trade seating",
                        qty=2,
                        unit_ex_vat=Decimal("2450.00"),
                    )
                ],
            )
        )
        await self._ensure_transaction()
        await invoice_service.create(
            InvoiceCreate(
                customer_id=naledi.id,
                issue_date=today - datetime.timedelta(days=40),
                lines=[
                    InvoiceLineCreate(
                        description="Playground open balance",
                        qty=1,
                        unit_ex_vat=Decimal("1800.00"),
                    )
                ],
            )
        )

    async def _seed_sofa_catalog_pack(self) -> None:
        if await self.sku_crud.get_by_our_ref(SOFA_PACK_MARKER_REF) is not None:
            return

        owner = await self._owner()

        _, bedfordview = await self._locations()
        today = shop_today()

        await self._ensure_transaction()
        sku_service = SkuService(self.db)
        supplier_service = SupplierService(self.db)
        crm = CustomersCrmService(self.db)
        laybys = LaybysService(self.db)
        invoice_service = InvoiceService(self.db)
        bill_service = BillService(self.db)
        await seed_categories(self.db, PLAYGROUND_CATEGORIES)

        skus = await self._create_opening_skus(sku_service, owner.id, "sofa_skus.csv")

        minotti = await self.supplier_crud.get_by_name_insensitive(MINOTTI_SUPPLIER_NAME)
        if minotti is None:
            await self._ensure_transaction()
            minotti = await supplier_service.create(
                SupplierCreate(name=MINOTTI_SUPPLIER_NAME, default_currency="EUR")
            )

        hyde_park = await self._customer_by_name_insensitive("Hyde Park Living")
        if hyde_park is None:
            await self._ensure_transaction()
            hyde_park_resp = await crm.create(
                CustomerCrmCreate(
                    name="Hyde Park Living",
                    email="studio@hydeparkliving.example.com",
                    phone="0110002001",
                    customer_type="retail",
                    price_tier="standard",
                )
            )
            hyde_park = await self._customer_by_name_insensitive(hyde_park_resp.name)
        assert hyde_park is not None

        sandton_trade = await self._customer_by_name_insensitive("Atelier Sandton Interiors")
        if sandton_trade is None:
            await self._ensure_transaction()
            sandton_resp = await crm.create(
                CustomerCrmCreate(
                    name="Atelier Sandton Interiors",
                    email="accounts@ateliersandton.example.com",
                    phone="0110002002",
                    customer_type="trade",
                    price_tier="trade",
                    vat_number="4987654321",
                )
            )
            sandton_trade = await self._customer_by_name_insensitive(sandton_resp.name)
        assert sandton_trade is not None

        camps_bay = await self._customer_by_name_insensitive("Camps Bay Home")
        if camps_bay is None:
            await self._ensure_transaction()
            camps_resp = await crm.create(
                CustomerCrmCreate(
                    name="Camps Bay Home",
                    email="hello@campsbayhome.example.com",
                    phone="0210002003",
                    customer_type="retail",
                    price_tier="standard",
                )
            )
            camps_bay = await self._customer_by_name_insensitive(camps_resp.name)
        assert camps_bay is not None

        if not await self._invoice_line_exists(VEL_TRADE_INVOICE_LINE):
            await self._ensure_transaction()
            await invoice_service.create(
                InvoiceCreate(
                    customer_id=sandton_trade.id,
                    issue_date=today,
                    lines=[
                        InvoiceLineCreate(
                            description=VEL_TRADE_INVOICE_LINE,
                            qty=1,
                            unit_ex_vat=Decimal("54950.00"),
                        )
                    ],
                )
            )

        if not await self._layby_with_notes_exists(VEL_LAYBY_NOTES):
            await self._ensure_transaction()
            await laybys.create(
                LaybyCreate(
                    customer_id=hyde_park.id,
                    location_id=bedfordview.id,
                    due_date=today + datetime.timedelta(days=120),
                    hold_stock=True,
                    deposit_amount=Decimal("15000.00"),
                    tender="card",
                    lines=[LaybyLineCreate(sku_id=skus[SOFA_PACK_MARKER_REF].id, qty=1)],
                    notes=VEL_LAYBY_NOTES,
                ),
                owner.id,
            )

        if not await self._bill_by_supplier_ref_exists(VEL_BILL_SUPPLIER_REF):
            await self._ensure_transaction()
            await bill_service.create(
                BillCreate(
                    supplier_id=minotti.id,
                    supplier_ref=VEL_BILL_SUPPLIER_REF,
                    issue_date=today,
                    currency="ZAR",
                    fx_to_zar=Decimal("1.00"),
                    lines=[
                        BillLineCreate(
                            description="Minotti container freight JHB",
                            qty=1,
                            unit_amount=Decimal("18500.00"),
                        )
                    ],
                )
            )

        _ = camps_bay

    async def _create_opening_skus(
        self, sku_service: SkuService, owner_id: uuid.UUID, filename: str
    ) -> dict[str, Sku]:
        """Create one SKU with opening stock per CSV row, keyed by ``our_ref``."""
        # Imported here so the API never reads the demo CSVs unless the seed runs.
        from app.services.playground_bi_catalog import load_rows

        rows = load_rows(filename)
        location_ids = {
            name: (await self._location_by_name(name)).id for name in {r["location"] for r in rows}
        }
        out: dict[str, Sku] = {}
        for row in rows:
            created = await sku_service.create(
                SkuCreate(
                    our_ref=row["our_ref"],
                    our_barcode=row["our_barcode"],
                    name=row["name"],
                    design=row["design"],
                    fabric=row["fabric"],
                    category=row["category"],
                    opening_location_id=location_ids[row["location"]],
                    opening_qty=int(row["qty"]),
                    opening_unit_cost_zar=Decimal(row["unit_cost"]),
                ),
                owner_id,
            )
            await sku_service.update(
                created.id,
                SkuUpdate(
                    retail_ex_vat=Decimal(row["retail_ex"]),
                    wholesale_ex_vat=Decimal(row["wholesale_ex"]),
                    category=row["category"],
                ),
            )
            if row["photo"]:
                await self._attach_photo_if_needed(sku_service, created.id, row["photo"])
            sku = await self.sku_crud.get_by_id(created.id)
            assert sku is not None
            out[sku.our_ref] = sku
        return out

    async def _attach_photo_if_needed(
        self,
        sku_service: SkuService,
        sku_id: uuid.UUID,
        photo_filename: str,
    ) -> None:
        sku = await self.sku_crud.get_by_id(sku_id)
        if sku is None or sku.photo_storage_key:
            return
        photo_path = PLAYGROUND_PHOTOS_DIR / photo_filename
        raw = photo_path.read_bytes()
        await sku_service.upload_photo(
            sku_id,
            UploadFile(file=BytesIO(raw), filename=photo_filename),
        )

    async def _customer_by_name_insensitive(self, name: str) -> Optional[Customer]:
        return (
            await self.db.execute(select(Customer).where(func.lower(Customer.name) == name.lower()))
        ).scalar_one_or_none()

    async def _invoice_line_exists(self, description: str) -> bool:
        row = (
            await self.db.execute(
                select(InvoiceLine.id).where(InvoiceLine.description == description).limit(1)
            )
        ).scalar_one_or_none()
        return row is not None

    async def _layby_with_notes_exists(self, notes: str) -> bool:
        row = (
            await self.db.execute(select(Layby.id).where(Layby.notes == notes).limit(1))
        ).scalar_one_or_none()
        return row is not None

    async def _bill_by_supplier_ref_exists(self, supplier_ref: str) -> bool:
        bill_crud = BillCRUD(self.db)
        for bill in await bill_crud.list_all():
            if bill.supplier_ref == supplier_ref:
                return True
        return False

    async def _owner(self, pack: str = "seed") -> User:
        owner = await self.user_crud.get_by_email(settings.seed_owner_email)
        if owner is None:
            raise NotFoundError(f"Owner user not found for playground {pack}")
        return owner

    async def _locations(self) -> tuple[Location, Location]:
        """The seeded warehouse (Kramerville) and showroom (Bedfordview)."""
        warehouse, showroom = [
            await self._location_by_name(name) for name, _type in LocationSeedService.SEED_ROWS[:2]
        ]
        return warehouse, showroom

    async def _location_by_name(self, name: str):
        location = await self.location_crud.get_active_by_name_insensitive(name)
        if location is None:
            raise NotFoundError(f"Location {name} not found")
        return location

    async def _ensure_transaction(self) -> None:
        if not self.db.in_transaction():
            await self.db.execute(select(1))
