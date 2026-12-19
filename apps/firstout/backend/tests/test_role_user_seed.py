"""Role user seed tests."""

from __future__ import annotations


from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.user import UserCRUD
from app.services.locations import LocationSeedService
from app.services.role_user_seed import RoleUserSeedService
from app.services.user_default_location import bedfordview_default_location_id


async def test_role_user_seed_backfills_null_till_default(async_db: AsyncSession) -> None:
    await LocationSeedService(async_db).seed_if_empty()
    user_crud = UserCRUD(async_db)
    till_user = await user_crud.get_by_email("till@example.com")
    assert till_user is not None
    till_user.default_location_id = None
    await user_crud.commit_refresh(till_user)

    bedford_id = await bedfordview_default_location_id(async_db)
    assert bedford_id is not None

    await RoleUserSeedService(async_db).seed()

    reloaded = await user_crud.get_by_email("till@example.com")
    assert reloaded is not None
    assert reloaded.default_location_id == bedford_id
