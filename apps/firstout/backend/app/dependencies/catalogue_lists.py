from __future__ import annotations


from app.dependencies.provide import provide
from app.services.catalogue_lists import CategoryService, MaterialService


get_category_service = provide(CategoryService)
get_material_service = provide(MaterialService)
