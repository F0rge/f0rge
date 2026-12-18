from __future__ import annotations


from app.dependencies.provide import provide
from app.services.sku_overview import SkuOverviewService
from app.services.sku_supplier_prices import SkuSupplierPriceService


get_sku_overview_service = provide(SkuOverviewService)
get_sku_supplier_price_service = provide(SkuSupplierPriceService)
