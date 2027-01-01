from __future__ import annotations

import uuid

from fastapi import Cookie, Header, HTTPException, Request, status
from starlette.middleware.base import BaseHTTPMiddleware, RequestResponseEndpoint
from starlette.responses import JSONResponse, Response

from f0rge_db.auth_context import user_id_ctx
from app.services.auth import JWT_COOKIE_NAME, decode_access_token

_ACCOUNT_HEADER = "X-Marrow-Account"
_AUTH_PREFIX = "/api/v1/auth/"


def _bearer_token(authorization: str | None) -> str | None:
    if authorization and authorization.startswith("Bearer "):
        return authorization[7:]
    return None


def _resolve_user_id(
    cookie: str | None,
    authorization: str | None,
) -> uuid.UUID | None:
    """Decode the first valid credential; prefer bearer over cookie when both work."""
    bearer = _bearer_token(authorization)
    for token in (bearer, cookie):
        if not token:
            continue
        try:
            return decode_access_token(token)
        except Exception:
            continue
    return None


class AuthContextMiddleware(BaseHTTPMiddleware):
    """Decode a valid JWT cookie (or bearer header) into the per-request user_id context."""

    async def dispatch(
        self,
        request: Request,
        call_next: RequestResponseEndpoint,
    ) -> Response:
        user_id = _resolve_user_id(
            request.cookies.get(JWT_COOKIE_NAME),
            request.headers.get("Authorization"),
        )
        token_ctx = user_id_ctx.set(user_id)
        try:
            if user_id is None:
                return await call_next(request)

            # A different tab can replace the cookie while a draft is open. The
            # optional header is a precondition only, never a source of identity.
            path = request.scope["path"]
            expected = request.headers.getlist(_ACCOUNT_HEADER)
            if expected and expected != [str(user_id)] and not path.startswith(_AUTH_PREFIX):
                return JSONResponse(
                    status_code=status.HTTP_409_CONFLICT,
                    content={"detail": "Account changed. Reload Marrow."},
                )

            response = await call_next(request)
            if (
                request.method == "GET"
                and path == f"{_AUTH_PREFIX}me"
                and response.status_code == status.HTTP_200_OK
            ):
                response.headers[_ACCOUNT_HEADER] = str(user_id)
            return response
        finally:
            user_id_ctx.reset(token_ctx)


async def get_current_user_id(
    ht_session: str | None = Cookie(default=None),
    authorization: str | None = Header(default=None, include_in_schema=False),
) -> uuid.UUID:
    if not ht_session and not _bearer_token(authorization):
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Not authenticated",
        )

    user_id = _resolve_user_id(ht_session, authorization)
    if user_id is None:
        raise HTTPException(
            status_code=status.HTTP_401_UNAUTHORIZED,
            detail="Invalid session",
        )
    user_id_ctx.set(user_id)
    return user_id


# Backward-compatible alias while routers migrate off session rows.
get_current_session = get_current_user_id
