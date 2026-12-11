from __future__ import annotations

import uuid
from urllib.parse import parse_qs, urlsplit

import boto3
import pytest
from pydantic import ValidationError

from app.config import Settings

from app.services import object_storage as storage
from f0rge_db.organisation import tenant_id_ctx

pytestmark = pytest.mark.no_db


def test_storage_requires_tenant(monkeypatch):
    monkeypatch.setattr(storage.settings, "bucket_name", "")
    token = tenant_id_ctx.set(None)
    try:
        with pytest.raises(PermissionError):
            storage.save_bytes("logo.png", b"synthetic")
    finally:
        tenant_id_ctx.reset(token)


def test_storage_namespaces_and_rejects_foreign_reference(monkeypatch):
    monkeypatch.setattr(storage.settings, "bucket_name", "")
    first, second = uuid.uuid4(), uuid.uuid4()
    token = tenant_id_ctx.set(first)
    try:
        reference = storage.save_bytes("branding/logo.png", b"first")
        assert f"tenants/{first}/branding/logo.png" in reference
        assert storage.read_bytes(reference) == b"first"
        tenant_id_ctx.set(second)
        second_reference = storage.save_bytes("branding/logo.png", b"second")
        assert storage.read_bytes(second_reference) == b"second"
        for action in (storage.read_bytes, storage.delete_object, storage.presigned_get_url):
            with pytest.raises(PermissionError):
                action(reference)
        with pytest.raises(PermissionError):
            storage.overwrite_bytes(reference, b"overwrite")
    finally:
        tenant_id_ctx.reset(token)


@pytest.mark.parametrize("path", ["../logo", "/tmp/logo", "a/../../logo", "a\\logo"])
def test_storage_rejects_traversal(path, monkeypatch):
    monkeypatch.setattr(storage.settings, "bucket_name", "")
    token = tenant_id_ctx.set(uuid.uuid4())
    try:
        with pytest.raises(ValueError):
            storage.save_bytes(path, b"synthetic")
    finally:
        tenant_id_ctx.reset(token)


@pytest.mark.parametrize(
    ("style", "host", "path"),
    [
        (None, "bucket.storage.invalid", "/tenants/team/photo.jpg"),
        ("auto", "storage.invalid", "/bucket/tenants/team/photo.jpg"),
        ("path", "storage.invalid", "/bucket/tenants/team/photo.jpg"),
        ("virtual", "bucket.storage.invalid", "/tenants/team/photo.jpg"),
    ],
)
def test_s3_url_style_from_environment(style, host, path, tmp_path, monkeypatch):
    # With no app override, boto3 must still inherit an existing SDK profile.
    config = tmp_path / "aws-config"
    config.write_text("[default]\ns3 =\n    addressing_style = virtual\n")
    monkeypatch.setenv("AWS_CONFIG_FILE", str(config))
    monkeypatch.setenv("AWS_SHARED_CREDENTIALS_FILE", str(tmp_path / "empty-credentials"))
    monkeypatch.setenv("AWS_PROFILE", "default")
    monkeypatch.setattr(boto3, "DEFAULT_SESSION", None)
    if style is None:
        monkeypatch.delenv("AWS_S3_URL_STYLE", raising=False)
    else:
        monkeypatch.setenv("AWS_S3_URL_STYLE", style)
    settings = Settings(
        _env_file=None,
        aws_access_key_id="synthetic",
        aws_secret_access_key="synthetic",
        aws_endpoint_url_s3="https://storage.invalid",
        aws_region="auto",
    )
    assert settings.aws_s3_url_style == style
    monkeypatch.setattr(storage, "settings", settings)
    # Presigning builds a real GetObject URL locally. Bypass the process-wide client cache.
    client = storage._s3_client.__wrapped__()
    try:
        assert client.meta.config.max_pool_connections == 16
        signed = client.generate_presigned_url(
            "get_object", Params={"Bucket": "bucket", "Key": "tenants/team/photo.jpg"}
        )
        url = urlsplit(signed)
        assert (url.hostname, url.path) == (host, path)
        assert {"X-Amz-Signature", "Signature"}.intersection(parse_qs(url.query))
    finally:
        client.close()


def test_s3_url_style_rejects_an_unknown_value(monkeypatch):
    monkeypatch.setenv("AWS_S3_URL_STYLE", "unknown")
    with pytest.raises(ValidationError, match="aws_s3_url_style"):
        Settings(_env_file=None)
