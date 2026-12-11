"""Copy missing objects between fenced Firstout buckets and verify both entire buckets."""

from __future__ import annotations

import argparse
import hashlib
import os
import sys
from contextlib import closing
from urllib.parse import urlencode

import boto3
from botocore.config import Config

# S3 representation headers retained alongside caller-supplied metadata and object tags.
HEADERS = (
    "ContentType",
    "ContentDisposition",
    "ContentEncoding",
    "ContentLanguage",
    "CacheControl",
    "Expires",
    "WebsiteRedirectLocation",
    "Metadata",
)


class VerificationError(Exception):
    """An operator-safe failure message without credentials or object identities."""


def connect(prefix):
    def setting(key):
        return os.environ[f"{prefix}_{key}"]

    style = setting("URL_STYLE")
    if style not in {"path", "virtual"}:
        raise VerificationError(
            "Set the URL style shown in Railway's bucket credentials"
        )
    client = boto3.client(
        "s3",
        endpoint_url=setting("ENDPOINT"),
        region_name=setting("REGION"),
        aws_access_key_id=setting("ACCESS_KEY_ID"),
        aws_secret_access_key=setting("SECRET_ACCESS_KEY"),
        config=Config(signature_version="s3v4", s3={"addressing_style": style}),
    )
    return client, setting("BUCKET")


def keys(client, bucket):
    pages = client.get_paginator("list_objects_v2").paginate(Bucket=bucket)
    return {entry["Key"] for page in pages for entry in page.get("Contents", [])}


def properties(client, bucket, key):
    params = {"Bucket": bucket, "Key": key}
    head = client.head_object(**params)
    headers = {name: head[name] for name in HEADERS if name in head}
    tags = {
        tag["Key"]: tag["Value"]
        for tag in client.get_object_tagging(**params)["TagSet"]
    }
    return headers, tags


def digest(client, bucket, key):
    response = client.get_object(Bucket=bucket, Key=key)
    sha = hashlib.sha256()
    size = 0
    with closing(response["Body"]) as body:
        for chunk in body.iter_chunks(chunk_size=1024 * 1024):
            sha.update(chunk)
            size += len(chunk)
    return size, sha.digest()


def transfer(source, source_bucket, dest, dest_bucket, copy_missing=False):
    if source_bucket == dest_bucket:
        raise VerificationError(
            "Source and destination must be distinct physical buckets"
        )
    source_keys = keys(source, source_bucket)
    dest_keys = keys(dest, dest_bucket)
    if dest_keys - source_keys:
        raise VerificationError("Destination contains extra keys")
    missing = source_keys - dest_keys
    if missing and not copy_missing:
        raise VerificationError("Destination is missing keys")
    for key in missing:
        headers, tags = properties(source, source_bucket, key)
        if tags:
            headers["Tagging"] = urlencode(tags)
        obj = source.get_object(Bucket=source_bucket, Key=key)
        with closing(obj["Body"]) as body:
            dest.upload_fileobj(body, dest_bucket, key, ExtraArgs=headers)

    byte_count = 0
    for key in source_keys:
        size, checksum = digest(source, source_bucket, key)
        if (size, checksum) != digest(dest, dest_bucket, key):
            raise VerificationError("Object bytes differ")
        if properties(source, source_bucket, key) != properties(dest, dest_bucket, key):
            raise VerificationError("Object metadata or tags differ")
        byte_count += size
    if (
        keys(source, source_bucket) != source_keys
        or keys(dest, dest_bucket) != source_keys
    ):
        raise VerificationError("Key sets changed during verification")
    return len(source_keys), byte_count


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--copy-missing",
        action="store_true",
        help="upload absent keys before verification",
    )
    args = parser.parse_args()
    try:
        count, total = transfer(*connect("SRC"), *connect("DST"), args.copy_missing)
    except Exception as exc:  # noqa: BLE001 - keep private object keys and URLs out of CLI errors.
        detail = str(exc) if isinstance(exc, VerificationError) else type(exc).__name__
        sys.exit(f"Bucket verification failed: {detail}")
    print(f"Verified {count} objects and {total} bytes, including metadata and tags.")
