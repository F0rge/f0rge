from __future__ import annotations

from typing import Literal, Optional
from urllib.parse import urlsplit

from pydantic import field_validator
from pydantic_settings import BaseSettings


class Settings(BaseSettings):
    database_url: str = "postgresql+asyncpg://firstout:firstout@localhost:5433/firstout"
    direct_database_url: str = ""
    cors_origins: list[str] = ["http://localhost:3003"]
    jwt_secret: str = ""
    record_workspace_signing_key: str = ""
    mcp_writes_enabled: bool = True
    mcp_token_signing_key: str = ""
    mcp_public_url: str = "https://api.firstout.co.za/mcp"
    clerk_enabled: bool = False
    clerk_issuer: str = ""
    clerk_authorized_parties: list[str] = []
    clerk_webhook_secret: str = ""
    clerk_secret_key: str = ""
    clerk_webhook_reconcile_enabled: bool = False
    clerk_import_enabled: bool = False
    tenant_isolation_mode: Literal["single_home", "enforced"] = "single_home"
    frontend_proxy_secret: str = ""
    billing_disabled: bool = True
    billing_test_mode: bool = True
    tenant_signup_enabled: bool = False
    cookie_secure: bool = False
    # Origin for links in email (password reset). Empty uses the first CORS origin.
    public_app_url: str = ""
    seed_owner_email: str = "owner@example.com"
    seed_owner_password: str = "change-me-owner"
    seed_till_password: str = "change-me-till"
    seed_books_password: str = "change-me-books"
    seed_warehouse_password: str = "change-me-warehouse"
    seed_buyer_password: str = "change-me-buyer"
    # Role logins, the storefront system user, and the Walk-in customer.
    # Off so a wiped database stays wiped. Owner bootstrap is separate.
    seed_boot_fixtures: bool = False
    seed_playground: bool = False
    # Background loop that emails overdue invoices. Tests turn this off.

    openrouter_api_key: str = ""
    openrouter_base_url: str = "https://openrouter.ai/api/v1"
    # Fallback when openrouter_document_model is empty.
    openrouter_model: str = "openai/gpt-4o-mini"
    # Vision-capable model for supplier proforma and invoice reading.
    # Text-layer PDFs are sent as text; photos and scans go to this model as images.
    openrouter_document_model: str = "openai/gpt-4o-mini"
    # Accepted for operators who set them. The document reader posts temperature 0
    # and does not send OpenRouter reasoning flags.
    openrouter_reasoning_effort: str = "low"
    openrouter_reasoning_exclude: bool = True

    storage_dir: str = "storage"
    bucket_name: str = ""
    aws_access_key_id: str = ""
    aws_secret_access_key: str = ""
    aws_endpoint_url_s3: str = ""
    aws_region: str = "auto"
    aws_s3_url_style: Optional[Literal["auto", "path", "virtual"]] = None
    default_storage_user_id: str = "firstout"
    ops_commerce_token: str = ""
    ops_commerce_company_id: str = ""
    ops_commerce_allowed_host: str = ""
    # Off until the storefront's commerce release accepts photo_token; older strict
    # contracts reject unknown keys. Off omits the key from the feed entirely.
    ops_commerce_photo_tokens_enabled: bool = False
    # Off until the storefront's commerce release accepts shop_category. On, the feed is
    # every photographed, unhidden SKU in a shop category (not storefront_published), each
    # with its shop_category; photo_token is sent too, whatever the setting above says.
    ops_commerce_auto_publish_enabled: bool = False

    @field_validator("record_workspace_signing_key")
    @classmethod
    def validate_record_workspace_signing_key(cls, value: str) -> str:
        if value and len(value) < 32:
            raise ValueError("RECORD_WORKSPACE_SIGNING_KEY must contain at least 32 characters")
        return value

    @field_validator("mcp_token_signing_key")
    @classmethod
    def validate_mcp_token_signing_key(cls, value: str) -> str:
        if value and len(value) < 32:
            raise ValueError("MCP_TOKEN_SIGNING_KEY must contain at least 32 characters")
        return value

    @field_validator("mcp_public_url")
    @classmethod
    def validate_mcp_public_url(cls, value: str) -> str:
        url = urlsplit(value)
        secure = url.scheme == "https" or (
            url.scheme == "http" and url.hostname in {"localhost", "127.0.0.1", "::1"}
        )
        if not (secure and url.hostname and url.path == "/mcp") or any(
            (url.username, url.password, url.query, url.fragment)
        ):
            raise ValueError(
                "MCP_PUBLIC_URL must be the public HTTPS /mcp URL or a loopback HTTP URL"
            )
        return value

    model_config = {"env_file": ".env", "extra": "ignore"}


settings = Settings()
