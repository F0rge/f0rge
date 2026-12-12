from __future__ import annotations

import uuid

from sqlalchemy.ext.asyncio import AsyncSession

from app.crud.role import RoleCRUD
from app.crud.user import TeamCRUD
from app.models.role import Role, RolePermission
from app.permissions import (
    PERMISSION_CATALOG,
    ROLE_PRESET_NAMES,
    ROLE_PRESETS,
    SYSTEM_ROLE_SLUGS,
    SLUG_OWNER,
    slugify_role_name,
    validate_permission_keys,
)
from app.schemas.role import RoleCreate, RoleResponse, RoleUpdate
from app.services.permissions import PermissionService
from f0rge_core.exceptions import ConflictError, NotFoundError, ValidationError
from f0rge_db.crud import unit_of_work


class RoleService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = RoleCRUD(db)
        self.permissions = PermissionService(db)

    async def list(self) -> list[RoleResponse]:
        return [self._to_response(role) for role in await self.crud.list_all()]

    async def create(self, data: RoleCreate, actor_id: uuid.UUID) -> RoleResponse:
        async with unit_of_work(self.db):
            await TeamCRUD(self.db).lock_current()
            actor_role = await self.permissions.require_staff_manager_role(actor_id)
            keys = self._validated_keys(data.permissions)
            await self.permissions.require_delegable_permissions(actor_role, keys)
            role = Role(
                slug=await self._unique_slug(data.name),
                name=data.name.strip(),
                is_system=False,
                is_owner_preset=False,
                permissions=[RolePermission(key=key) for key in keys],
            )
            await self.crud.add_and_flush(role)
        reloaded = await self.crud.get_by_id(role.id)
        assert reloaded is not None
        return self._to_response(reloaded)

    async def update(
        self, role_id: uuid.UUID, data: RoleUpdate, actor_id: uuid.UUID
    ) -> RoleResponse:
        await TeamCRUD(self.db).lock_current()
        actor_role = await self.permissions.require_staff_manager_role(actor_id)
        role = await self.crud.get_by_id(role_id, refresh=True)
        if role is None:
            raise NotFoundError("Role not found")
        if role.is_system:
            raise ConflictError("Cannot modify a system role")

        keys = None if data.permissions is None else self._validated_keys(data.permissions)
        current_keys = {permission.key for permission in role.permissions}
        await self.permissions.require_delegable_permissions(
            actor_role, current_keys.union(keys or ()), edited_role=role.slug
        )
        if data.name is not None:
            role.name = data.name.strip()
        if keys is not None and current_keys != set(keys):
            await self.crud.invalidate_pending_invitations(role.slug)
            role.permissions.clear()
            await self.db.flush()
            for key in keys:
                role.permissions.append(RolePermission(role_id=role.id, key=key))

        await self.crud.commit_refresh(role)
        reloaded = await self.crud.get_by_id(role.id)
        assert reloaded is not None
        return self._to_response(reloaded)

    @staticmethod
    def _validated_keys(permissions: list[str]) -> list[str]:
        try:
            return validate_permission_keys(permissions)
        except ValueError as exc:
            raise ValidationError(str(exc)) from exc

    async def delete(self, role_id: uuid.UUID, actor_id: uuid.UUID) -> None:
        # Staff assignments and invitation changes take the same team lock.
        await TeamCRUD(self.db).lock_current()
        actor_role = await self.permissions.require_staff_manager_role(actor_id)
        role = await self.crud.get_by_id(role_id, refresh=True)
        if role is None:
            raise NotFoundError("Role not found")
        reason = await self.deletion_block_reason(role)
        if reason is not None:
            raise ConflictError(reason)
        await self.permissions.require_delegable_permissions(
            actor_role, (permission.key for permission in role.permissions), edited_role=role.slug
        )
        await self.crud.delete_and_commit(role)

    async def deletion_block_reason(self, role: Role) -> str | None:
        if role.is_system:
            return "Cannot delete a system role"
        if await self.crud.count_users_with_slug(role.slug):
            return "Cannot delete a role that is still assigned to staff"
        if await self.crud.has_pending_invitation(role.slug):
            return "Cannot delete a role used by a pending staff invitation"
        return None

    async def _unique_slug(self, name: str) -> str:
        base = slugify_role_name(name)
        slug = base
        suffix = 2
        while await self.crud.get_by_slug(slug) is not None:
            slug = slugify_role_name(name, suffix)
            suffix += 1
        return slug

    def _to_response(self, role: Role) -> RoleResponse:
        return RoleResponse(
            id=role.id,
            slug=role.slug,
            name=role.name,
            is_system=role.is_system,
            is_owner_preset=role.is_owner_preset,
            permissions=sorted(permission.key for permission in role.permissions),
        )


class RoleSeedService:
    def __init__(self, db: AsyncSession) -> None:
        self.db = db
        self.crud = RoleCRUD(db)

    async def seed(self) -> None:
        async with unit_of_work(self.db):
            await TeamCRUD(self.db).lock_current()
            for slug in SYSTEM_ROLE_SLUGS:
                desired = (
                    frozenset(PERMISSION_CATALOG) if slug == SLUG_OWNER else ROLE_PRESETS[slug]
                )
                role = await self.crud.get_by_slug(slug)
                if role is None:
                    await self.crud.add_and_flush(
                        Role(
                            slug=slug,
                            name=ROLE_PRESET_NAMES[slug],
                            is_system=True,
                            is_owner_preset=slug == SLUG_OWNER,
                            permissions=[RolePermission(key=key) for key in sorted(desired)],
                        )
                    )
                    continue
                owner_changed = role.is_owner_preset != (slug == SLUG_OWNER)
                role.name = ROLE_PRESET_NAMES[slug]
                role.is_system = True
                role.is_owner_preset = slug == SLUG_OWNER
                existing = {permission.key for permission in role.permissions}
                desired = desired | existing  # Never strip inventoried grants during rollout.
                if owner_changed or existing != desired:
                    await self.crud.invalidate_pending_invitations(role.slug)
                if existing == desired:
                    continue
                role.permissions.clear()
                await self.db.flush()
                for key in sorted(desired):
                    role.permissions.append(RolePermission(role_id=role.id, key=key))
