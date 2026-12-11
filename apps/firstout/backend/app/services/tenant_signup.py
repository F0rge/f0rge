"""Verified identity onboarding; tenant data is inaccessible until membership exists."""

from __future__ import annotations

import hashlib
import json
import uuid
from typing import Optional

from sqlalchemy import func, or_, select, text
from sqlalchemy.ext.asyncio import AsyncSession

from app.config import settings
from app.crud.user import TeamCRUD
from app.exceptions import ForbiddenError
from app.models.catalogue_list import DEFAULT_MATERIALS, Material, SkuCategory
from app.models.customer import Customer
from app.models.location import Location, LocationType
from app.models.location_bin import new_floor_bin
from app.models.membership import Membership
from app.models.role import Role, RolePermission
from app.models.team import Team
from app.models.team_settings import TeamSettings
from app.models.tenant_onboarding import TenantInvitation, TenantProvisioningAttempt
from app.models.user import User
from app.permissions import ROLE_PRESETS, ROLE_PRESET_NAMES, USERS_MANAGE
from app.schemas.tenant_signup import OrganisationInvitationCreate, SignupIntent, StaffCapacity
from app.services.clerk import ClerkSession
from app.services.clerk_api import ClerkAPI, MAX_MEMBERS, verified_primary_email
from app.services.document_numbering import DocumentNumberingService
from app.services.permissions import PermissionService
from app.services.staff_identity import staff_identity_ctx
from f0rge_core.exceptions import ConflictError, NotFoundError, UnauthorizedError, ValidationError
from f0rge_db.crud import unit_of_work
from f0rge_db.organisation import apply_tenant_context, tenant_id_ctx


def organisation_url() -> str:
    return (settings.public_app_url or "https://app.firstout.co.za").rstrip("/") + "/"


def signup_status() -> dict:
    return {
        "enabled": settings.tenant_signup_enabled
        and settings.tenant_isolation_mode == "enforced"
        and settings.clerk_enabled,
        "billing_disabled": settings.billing_disabled,
        "billing_test_mode": settings.billing_test_mode,
        "mode": "self-service",
        "max_members": MAX_MEMBERS,
    }


def require_signup() -> None:
    if not signup_status()["enabled"]:
        raise ValidationError("Organisation signup is not enabled")
    if not settings.billing_disabled:
        raise ValidationError("Paid signup is not supported")


def organisation_response(team: Team, role: str) -> dict:
    return {
        "id": team.id,
        "name": team.name,
        "slug": team.slug,
        "clerk_org_id": team.clerk_org_id,
        "role": role,
        "url": organisation_url(),
    }


class TenantSignupService:
    def __init__(self, db: AsyncSession, provider: ClerkAPI) -> None:
        self.db = db
        self.provider = provider

    async def preview(self, data: SignupIntent) -> dict:
        require_signup()
        return {"name": data.name, "slug": data.slug, "billing": "disabled", "provisioned": False}

    async def me(self, identity: ClerkSession) -> dict:
        if settings.tenant_isolation_mode != "enforced" or not settings.clerk_enabled:
            raise ValidationError("Organisation access is not enabled")
        profile = await self.provider.user(identity.user_id)
        email = verified_primary_email(profile)
        await self.reconcile_invitations(identity.user_id, profile)
        user = await self.db.scalar(select(User).where(User.clerk_user_id == identity.user_id))
        organisations = []
        if user is not None:
            if user.is_disabled:
                raise UnauthorizedError("Account is disabled")
            rows = (
                await self.db.execute(
                    select(Team, Membership)
                    .join(Membership, Team.id == Membership.team_id)
                    .where(
                        Membership.user_id == user.id,
                        Membership.is_disabled.is_(False),
                        Team.status == "active",
                    )
                )
            ).all()
            organisations = [
                organisation_response(
                    team, user.role if membership.is_legacy_home else membership.role
                )
                for team, membership in rows
            ]
        return {
            "clerk_user_id": identity.user_id,
            "email": email,
            "display_name": profile_name(profile),
            "organisations": organisations,
        }

    async def create(self, identity: ClerkSession, data: SignupIntent) -> dict:
        require_signup()
        profile = await self.provider.user(identity.user_id)
        email = verified_primary_email(profile)
        existing_user = await self._identity(identity.user_id, email)
        attempt = await self._reserve(identity.user_id, data)
        if attempt.result_team_id:
            team = await self.db.get(Team, attempt.result_team_id)
            return organisation_response(team, "owner")
        # Persist the external organisation ID separately. If the response/commit is
        # lost, Clerk's private operation marker recovers only this exact attempt.
        async with unit_of_work(self.db):
            attempt = await self.db.scalar(
                select(TenantProvisioningAttempt)
                .where(TenantProvisioningAttempt.id == attempt.id)
                .with_for_update()
            )
            if not attempt.clerk_org_id:
                attempt.clerk_org_id = await self.provider.ensure_organisation(
                    name=data.name,
                    slug=data.slug,
                    created_by=identity.user_id,
                    operation_id=str(attempt.id),
                )
        async with unit_of_work(self.db):
            attempt = await self.db.scalar(
                select(TenantProvisioningAttempt)
                .where(TenantProvisioningAttempt.id == attempt.id)
                .with_for_update()
            )
            if attempt.result_team_id:
                team = await self.db.get(Team, attempt.result_team_id)
                return organisation_response(team, "owner")
            # Serialize all new directory identities for this verified subject.
            await self.db.execute(
                text("SELECT pg_advisory_xact_lock(hashtextextended(:key,0))"),
                {"key": "clerk-user:" + identity.user_id},
            )
            existing_user = await self._identity(identity.user_id, email)
            team = Team(
                name=data.name, slug=data.slug, clerk_org_id=attempt.clerk_org_id, status="active"
            )
            self.db.add(team)
            await self.db.flush()
            await apply_tenant_context(self.db, team.id)
            token = tenant_id_ctx.set(team.id)
            try:
                location = Location(
                    team_id=team.id, name=data.location_name, type=LocationType.SHOWROOM
                )
                self.db.add(location)
                await self.db.flush()
                self.db.add(new_floor_bin(location.id))
                user = existing_user
                if user is None:
                    user = User(
                        team_id=team.id,
                        email=email,
                        clerk_user_id=identity.user_id,
                        password_hash="!clerk-only",
                        display_name=profile_name(profile),
                        role="owner",
                        default_location_id=location.id,
                        is_disabled=False,
                    )
                    self.db.add(user)
                    await self.db.flush()
                self.db.add(
                    Membership(
                        team_id=team.id,
                        user_id=user.id,
                        role="owner",
                        permission_source="clerk",
                        is_legacy_home=False,
                        is_disabled=False,
                        default_location_id=location.id,
                    )
                )
                for slug, keys in ROLE_PRESETS.items():
                    self.db.add(
                        Role(
                            team_id=team.id,
                            slug=slug,
                            name=ROLE_PRESET_NAMES[slug],
                            is_system=True,
                            is_owner_preset=slug == "owner",
                            permissions=[
                                RolePermission(team_id=team.id, key=key) for key in sorted(keys)
                            ],
                        )
                    )
                self.db.add(
                    TeamSettings(
                        team_id=team.id,
                        legal_name=data.legal_name or data.name,
                        address=data.address,
                        vat_number=data.vat_number,
                        default_till_location_id=location.id,
                    )
                )
                await self._bootstrap_accounts()
                self._bootstrap_catalogue_lists()
                await DocumentNumberingService(self.db).ensure_all_for_team(team.id)
                self.db.add(Customer(team_id=team.id, name="Walk-in customer"))
                attempt.result_team_id = team.id
                await self.db.flush()
            finally:
                tenant_id_ctx.reset(token)
        return organisation_response(team, "owner")

    async def _reserve(self, subject: str, data: SignupIntent) -> TenantProvisioningAttempt:
        digest = hashlib.sha256(json.dumps(data.model_dump(), sort_keys=True).encode()).hexdigest()
        async with unit_of_work(self.db):
            await self.db.execute(
                text("SELECT pg_advisory_xact_lock(hashtextextended(:key,0))"),
                {"key": "tenant-signup:" + subject},
            )
            await self.db.execute(
                text("SELECT pg_advisory_xact_lock(hashtextextended(:key,0))"),
                {"key": "tenant-signup-slug:" + data.slug},
            )
            attempt = await self.db.scalar(
                select(TenantProvisioningAttempt)
                .where(TenantProvisioningAttempt.slug == data.slug)
                .with_for_update()
            )
            if attempt:
                if attempt.clerk_user_id != subject or attempt.payload_digest != digest:
                    raise ConflictError("Business URL is reserved by another signup request")
                return attempt
            if await self.db.scalar(select(Team.id).where(Team.slug == data.slug)):
                raise ConflictError("Business URL is already in use")
            count = await self.db.scalar(
                select(func.count())
                .select_from(TenantProvisioningAttempt)
                .where(TenantProvisioningAttempt.clerk_user_id == subject)
            )
            if count >= 3:
                raise ValidationError("You may create up to three organisations")
            attempt = TenantProvisioningAttempt(
                clerk_user_id=subject, slug=data.slug, payload_digest=digest
            )
            self.db.add(attempt)
            await self.db.flush()
        return attempt

    async def _identity(self, subject: str, email: str) -> Optional[User]:
        user = await self.db.scalar(select(User).where(User.clerk_user_id == subject))
        if user is not None:
            if user.is_disabled:
                raise UnauthorizedError("Account is disabled")
            return user
        if await self.db.scalar(select(User.id).where(func.lower(User.email) == email.lower())):
            raise ConflictError(
                "This email has an existing staff account. Sign in with your existing login; an administrator must link it explicitly."
            )
        return None

    async def _bootstrap_accounts(self) -> None:
        from app.services.chart_of_accounts import (
            BANK_ACCOUNT_SEEDS,
            CATEGORY_ACCOUNTS,
            CATEGORY_MAPS,
            CHART_OF_ACCOUNTS,
            CODE_BANK,
            CODE_OPENING,
            CODE_DEPOSITS,
            AccountType,
            CategoryAccountMap,
            ChartOfAccountsSeedService,
        )

        records = {
            code: (name, kind) for code, name, kind in (*CHART_OF_ACCOUNTS, *CATEGORY_ACCOUNTS)
        }
        records[CODE_OPENING] = ("Opening balances", AccountType.EQUITY)
        records[CODE_DEPOSITS] = ("Customer deposits", AccountType.LIABILITY)
        records.update({code: (name, AccountType.ASSET) for code, name in BANK_ACCOUNT_SEEDS})
        bank_codes = {CODE_BANK, *(code for code, _name in BANK_ACCOUNT_SEEDS)}
        for code, (name, kind) in records.items():
            self.db.add(
                ChartOfAccountsSeedService._system_account(
                    code, name, kind, is_bank=code in bank_codes
                )
            )
        await self.db.flush()
        for category, sales, cogs, adjustments, count_var in CATEGORY_MAPS:
            self.db.add(
                CategoryAccountMap(
                    category=category,
                    sales_code=sales,
                    cogs_code=cogs,
                    stock_adj_code=adjustments,
                    count_var_code=count_var,
                )
            )

    def _bootstrap_catalogue_lists(self) -> None:
        """One category per default ledger category, and the default materials."""
        from app.crud.ops_commerce import SHOP_CATEGORIES
        from app.services.chart_of_accounts import CATEGORY_MAPS

        for category, *_codes in CATEGORY_MAPS:
            self.db.add(
                SkuCategory(name=category, shop_category=SHOP_CATEGORIES.get(category.lower()))
            )
        for name, family in DEFAULT_MATERIALS:
            self.db.add(Material(name=name, family=family))

    async def reconcile_invitations(self, subject: str, profile: dict) -> None:
        """Provider membership plus a persisted local invite are both required."""
        from app.database import tenant_session

        email = verified_primary_email(profile)
        memberships = await self.provider.memberships_for_user(subject)
        for remote in memberships:
            org_id = remote.get("organization", {}).get("id")
            team = await self.db.scalar(
                select(Team).where(Team.clerk_org_id == org_id, Team.status == "active")
            )
            marker = (remote.get("public_metadata") or {}).get("firstout_invitation_id")
            if team is None or not marker:
                continue
            try:
                invitation_id = uuid.UUID(str(marker))
            except ValueError:
                continue
            async with tenant_session(team.id) as scoped:
                async with unit_of_work(scoped):
                    await TeamCRUD(scoped).lock_current()
                    invite = await scoped.scalar(
                        select(TenantInvitation)
                        .where(
                            or_(
                                TenantInvitation.id == invitation_id,
                                TenantInvitation.reissued_from_id == invitation_id,
                            ),
                            TenantInvitation.team_id == team.id,
                            TenantInvitation.email == email,
                            TenantInvitation.status == "pending",
                        )
                        .with_for_update()
                        .execution_options(populate_existing=True)
                    )
                    if invite is None:
                        continue
                    permission_service = PermissionService(scoped)
                    if not await permission_service.invitation_approval_is_current(
                        invite.invited_by_user_id, invite.role, invite.approved_keys
                    ):
                        invite.status = "revoked"
                        continue
                    user = await scoped.scalar(select(User).where(User.clerk_user_id == subject))
                    if user is None:
                        if await scoped.scalar(
                            select(User.id).where(func.lower(User.email) == email)
                        ):
                            continue  # Never link a legacy identity based only on matching email.
                        user = User(
                            team_id=team.id,
                            email=email,
                            clerk_user_id=subject,
                            password_hash="!clerk-only",
                            display_name=profile_name(profile),
                            role=invite.role,
                            is_disabled=False,
                        )
                        scoped.add(user)
                        await scoped.flush()
                    if user.is_disabled:
                        continue
                    existing = await scoped.scalar(
                        select(Membership).where(
                            Membership.user_id == user.id, Membership.team_id == team.id
                        )
                    )
                    if existing is None:
                        scoped.add(
                            Membership(
                                team_id=team.id,
                                user_id=user.id,
                                role=invite.role,
                                permission_source="clerk",
                                is_disabled=False,
                                is_legacy_home=False,
                            )
                        )
                    await scoped.execute(
                        text("SET LOCAL firstout.invitation_approval_writer = '1'")
                    )
                    invite.status = "accepted"


def profile_name(profile: dict) -> str:
    return (
        " ".join(str(profile.get(key) or "").strip() for key in ("first_name", "last_name")).strip()
        or profile.get("username")
        or ""
    )


class OrganisationService:
    def __init__(self, db: AsyncSession, provider: ClerkAPI) -> None:
        self.db = db
        self.provider = provider

    def _identity(self):
        identity = staff_identity_ctx.get()
        if identity is None:
            raise UnauthorizedError("Organisation membership is required")
        return identity

    async def current(self) -> dict:
        identity = self._identity()
        team = await self.db.get(Team, identity.team_id)
        count = await self.db.scalar(
            select(func.count())
            .select_from(Membership)
            .where(Membership.team_id == identity.team_id, Membership.is_disabled.is_(False))
        )
        return {
            **organisation_response(team, identity.role),
            "member_count": count,
            "max_members": await self._member_limit(team),
        }

    async def staff_capacity(self) -> StaffCapacity:
        identity = self._identity()
        await self._require_manage(identity.user_id)
        team = await self.db.get(Team, identity.team_id)
        return await self._staff_capacity(team)

    async def _staff_capacity(
        self, team: Team, provider_members: Optional[list[dict]] = None
    ) -> StaffCapacity:
        active = await self.db.scalar(
            select(func.count())
            .select_from(Membership)
            .join(User, User.id == Membership.user_id)
            .where(
                Membership.team_id == team.id,
                Membership.is_disabled.is_(False),
                User.is_disabled.is_(False),
                User.role != "system",
            )
        )
        pending = await self.db.scalar(
            select(func.count())
            .select_from(TenantInvitation)
            .where(
                TenantInvitation.team_id == team.id,
                TenantInvitation.status == "pending",
                TenantInvitation.reissued_from_id.is_(None),
            )
        )
        if provider_members is None:
            provider_members = (
                await self.provider.members(team.clerk_org_id) if team.clerk_org_id else []
            )
        return StaffCapacity(
            active_count=active or 0,
            member_count=max(active or 0, len(provider_members)),
            pending_count=pending or 0,
            max_members=await self._member_limit(team),
        )

    async def _member_limit(self, team: Team) -> int:
        if team.clerk_org_id and settings.clerk_secret_key:
            remote = await self.provider.organisation(team.clerk_org_id)
            limit = remote.get("max_allowed_memberships") if remote else None
            if isinstance(limit, int) and 0 < limit <= 20:
                return limit
            raise ValidationError("The organisation membership limit needs review")
        return MAX_MEMBERS

    async def invitations(self) -> list[dict]:
        identity = self._identity()
        await self._require_manage(identity.user_id)
        rows = await self.db.scalars(
            select(TenantInvitation)
            .where(TenantInvitation.team_id == identity.team_id)
            .order_by(TenantInvitation.created_at.desc())
        )
        return [invitation_response(row) for row in rows]

    async def invite(self, data: OrganisationInvitationCreate) -> dict:
        identity = self._identity()
        email = str(data.email).lower()
        async with unit_of_work(self.db):
            await TeamCRUD(self.db).lock_current()
            permissions = PermissionService(self.db)
            actor_role = await permissions.require_staff_manager_role(identity.user_id)
            team = await self.db.get(Team, identity.team_id)
            user = await self.db.get(User, identity.user_id)
            if not team.clerk_org_id or not user.clerk_user_id:
                raise ValidationError(
                    "Link this organisation and your account to Clerk before inviting staff"
                )
            role = await self.db.scalar(
                select(Role).where(Role.team_id == team.id, Role.slug == data.role)
            )
            if role is None:
                raise ValidationError("Select an existing Firstout role")
            approved_keys = await permissions.require_invitation_role(actor_role, role.slug)
            if await self.db.scalar(
                select(User.id)
                .join(Membership, Membership.user_id == User.id)
                .where(Membership.team_id == team.id, func.lower(User.email) == email)
            ):
                raise ConflictError("This person already belongs to the organisation")
            invite = await self.db.scalar(
                select(TenantInvitation)
                .where(
                    TenantInvitation.team_id == team.id,
                    TenantInvitation.email == email,
                    TenantInvitation.status == "pending",
                )
                .with_for_update()
                .execution_options(populate_existing=True)
            )
            if invite is not None and not await permissions.invitation_approval_is_current(
                invite.invited_by_user_id, invite.role, invite.approved_keys
            ):
                invite.status = "revoked"
                await self.db.flush()
                invite = None
            if invite is not None and invite.role != data.role:
                raise ConflictError("An invitation for this email already has a different role")
            if invite is None:
                provider_members = await self.provider.members(team.clerk_org_id)
                withdrawn = await self._revoked_invitation_ids(team, email)
                reissued_from_id = self._accepted_invitation_marker(provider_members, withdrawn)
                if reissued_from_id is None:
                    capacity = await self._staff_capacity(team, provider_members)
                    if capacity.member_count + capacity.pending_count >= capacity.max_members:
                        raise ValidationError(
                            f"This organisation supports {capacity.max_members} staff, including its owner"
                        )
                invite = TenantInvitation(
                    team_id=team.id,
                    email=email,
                    role=data.role,
                    status="pending",
                    invited_by_user_id=user.id,
                    approved_keys=approved_keys,
                    reissued_from_id=reissued_from_id,
                )
                self.db.add(invite)
                await self.db.flush()
        # The local approval survives an upstream success followed by a lost response.
        async with unit_of_work(self.db):
            await TeamCRUD(self.db).lock_current()
            invite = await self.db.scalar(
                select(TenantInvitation)
                .where(TenantInvitation.id == invite.id, TenantInvitation.team_id == team.id)
                .with_for_update()
                .execution_options(populate_existing=True)
            )
            if invite is not None and invite.status == "accepted":
                return invitation_response(invite)
            if invite is None or invite.status != "pending":
                raise ConflictError("This invitation is no longer pending")
            if not await permissions.invitation_approval_is_current(
                invite.invited_by_user_id, invite.role, invite.approved_keys
            ):
                invite.status = "revoked"
            elif not invite.clerk_invitation_id and invite.reissued_from_id is None:
                withdrawn = await self._revoked_invitation_ids(team, email)
                if withdrawn:
                    members = await self.provider.members(team.clerk_org_id)
                    invite.reissued_from_id = self._accepted_invitation_marker(members, withdrawn)
                if invite.reissued_from_id is None:
                    await self._clear_revoked_provider_invitations(
                        team, withdrawn, user.clerk_user_id
                    )
                    remote = await self.provider.invite(
                        team.clerk_org_id,
                        email=email,
                        inviter=user.clerk_user_id,
                        invitation_id=str(invite.id),
                    )
                    invite.clerk_invitation_id = remote["id"]
        if invite.status == "revoked":
            raise ConflictError("This invitation needs fresh approval")
        return invitation_response(invite)

    async def _revoked_invitation_ids(self, team: Team, email: str) -> dict[str, uuid.UUID]:
        return {
            str(invitation_id): invitation_id
            for invitation_id in await self.db.scalars(
                select(TenantInvitation.id).where(
                    TenantInvitation.team_id == team.id,
                    TenantInvitation.email == email,
                    TenantInvitation.status == "revoked",
                )
            )
        }

    @staticmethod
    def _accepted_invitation_marker(
        members: list[dict], revoked: dict[str, uuid.UUID]
    ) -> Optional[uuid.UUID]:
        markers = {
            revoked[marker]
            for member in members
            if isinstance(
                marker := (member.get("public_metadata") or {}).get("firstout_invitation_id"),
                str,
            )
            and marker in revoked
        }
        if len(markers) > 1:
            raise ConflictError("Multiple Clerk memberships match this invitation history")
        return next(iter(markers), None)

    async def _clear_revoked_provider_invitations(
        self, team: Team, revoked: dict[str, uuid.UUID], requester: str
    ) -> None:
        if revoked:
            for remote in await self.provider.invitations(team.clerk_org_id):
                if remote.get("public_metadata", {}).get("firstout_invitation_id") in revoked:
                    await self.provider.revoke_invitation(
                        team.clerk_org_id, remote["id"], requester
                    )

    async def _require_manage(self, user_id: uuid.UUID) -> None:
        if not await PermissionService(self.db).has_permission(user_id, USERS_MANAGE):
            raise ForbiddenError("Staff management permission is required")

    async def revoke(self, invitation_id: uuid.UUID) -> None:
        identity = self._identity()
        async with unit_of_work(self.db):
            await TeamCRUD(self.db).lock_current()
            actor_role = await PermissionService(self.db).require_staff_manager_role(
                identity.user_id
            )
            invite = await self.db.scalar(
                select(TenantInvitation)
                .where(
                    TenantInvitation.id == invitation_id,
                    TenantInvitation.team_id == identity.team_id,
                )
                .with_for_update()
                .execution_options(populate_existing=True)
            )
            if invite is None:
                raise NotFoundError("Invitation not found")
            await PermissionService(self.db).require_invitation_role(actor_role, invite.role)
            if invite.status == "accepted":
                raise ConflictError("This invitation has already been accepted")
            if invite.status == "revoked":
                return
            team = await self.db.get(Team, identity.team_id)
            user = await self.db.get(User, identity.user_id)
            if invite.clerk_invitation_id:
                await self.provider.revoke_invitation(
                    team.clerk_org_id, invite.clerk_invitation_id, user.clerk_user_id
                )
            elif invite.reissued_from_id is None:
                # A lost create response may still have created the external invite.
                for remote in await self.provider.invitations(team.clerk_org_id):
                    if remote.get("public_metadata", {}).get("firstout_invitation_id") == str(
                        invite.id
                    ):
                        await self.provider.revoke_invitation(
                            team.clerk_org_id, remote["id"], user.clerk_user_id
                        )
            invite.status = "revoked"


def invitation_response(invite: TenantInvitation) -> dict:
    return {
        "id": invite.id,
        "email": invite.email,
        "role": invite.role,
        "status": invite.status,
        "delivery_confirmed": bool(invite.clerk_invitation_id or invite.reissued_from_id)
        or invite.status == "accepted",
    }
