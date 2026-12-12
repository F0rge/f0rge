from __future__ import annotations

import uuid

from fastapi import APIRouter, BackgroundTasks, Depends, Request, Response, status
from sqlalchemy.ext.asyncio import AsyncSession

from app.database import get_db
from app.middleware.auth import (
    get_staff_tab_credential,
    require_active_staff_tab,
    staff_tab_conflict,
)

from app.dependencies.tenant_signup import get_clerk_api
from app.dependencies.auth import (
    get_auth_service,
    get_current_user_id,
    get_password_reset_service,
)
from app.schemas.auth import (
    LoginRequest,
    LoginResponse,
    MeResponse,
    PasswordResetConfirmRequest,
    PasswordResetMessage,
    PasswordResetRequest,
    StaffTabClaim,
)
from app.services.auth import AuthService
from app.services.clerk_api import ClerkAPI
from app.services.password_reset import PasswordResetService
from app.services.staff_tab import StaffTabCredential, StaffTabService

router = APIRouter(prefix="/api/v1/auth", tags=["auth"])


@router.post("/login", response_model=LoginResponse)
async def login(
    body: LoginRequest,
    request: Request,
    response: Response,
    service: AuthService = Depends(get_auth_service),
):
    return await service.login(body.email, body.password, response, request)


@router.post("/logout", status_code=status.HTTP_204_NO_CONTENT)
async def logout(
    response: Response,
    service: AuthService = Depends(get_auth_service),
):
    await service.logout(response)


@router.post("/forgot-password", response_model=PasswordResetMessage)
async def forgot_password(
    body: PasswordResetRequest,
    request: Request,
    background: BackgroundTasks,
    service: PasswordResetService = Depends(get_password_reset_service),
):
    return await service.request_reset(body.email, request, background)


@router.post("/reset-password", response_model=PasswordResetMessage)
async def reset_password(
    body: PasswordResetConfirmRequest,
    request: Request,
    service: PasswordResetService = Depends(get_password_reset_service),
):
    return await service.confirm_reset(body, request)


@router.get("/me", response_model=MeResponse)
async def me(
    user_id: uuid.UUID = Depends(get_current_user_id),
    service: AuthService = Depends(get_auth_service),
):
    return await service.get_me(user_id)


@router.post("/staff-tab", status_code=status.HTTP_204_NO_CONTENT)
async def claim_staff_tab(
    body: StaffTabClaim,
    credential: StaffTabCredential = Depends(get_staff_tab_credential),
    db: AsyncSession = Depends(get_db),
    clerk: ClerkAPI = Depends(get_clerk_api),
) -> None:
    if not await StaffTabService(db).claim(credential, clerk, take_over=body.take_over):
        raise staff_tab_conflict()


@router.get(
    "/staff-tab",
    status_code=status.HTTP_204_NO_CONTENT,
    dependencies=[Depends(require_active_staff_tab)],
)
async def check_staff_tab() -> None:
    pass


@router.post("/staff-tab/sign-out", status_code=status.HTTP_204_NO_CONTENT)
async def sign_out_staff_tab(
    credential: StaffTabCredential = Depends(get_staff_tab_credential),
    db: AsyncSession = Depends(get_db),
    clerk: ClerkAPI = Depends(get_clerk_api),
) -> None:
    if not await StaffTabService(db).sign_out(credential, clerk):
        raise staff_tab_conflict()
