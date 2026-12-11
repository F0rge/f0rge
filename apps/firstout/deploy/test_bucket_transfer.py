"""Run locally with moto's S3 emulator. No Railway access is required."""

from __future__ import annotations

import unittest
from unittest.mock import patch

import boto3
from bucket_transfer import VerificationError, transfer
from moto import mock_aws


class BucketTransferTest(unittest.TestCase):
    @patch.dict("os.environ", {"MOTO_S3_DEFAULT_MAX_KEYS": "2"})
    @mock_aws
    def test_move_compare_and_recover_after_writes(self):
        client = boto3.client("s3", region_name="us-east-1")
        original, promoted, recovered = (
            "fixture-west",
            "fixture-east",
            "fixture-recovered",
        )
        for bucket in [original, promoted, recovered]:
            client.create_bucket(Bucket=bucket)

        fixture = {
            "tenants/1/photo+1": b"01234",
            "empty/": b"",
            "multipart": b"x" * (9 * 1024**2),
            "café": b"1234",
        }
        for key, body in fixture.items():
            client.put_object(
                Bucket=original,
                Key=key,
                Body=body,
                ContentType="image/png",
                CacheControl="private",
                Metadata={"kind": "sku"},
                Tagging="label=a%2Bb",
            )

        def compare(source, dest, copy=False):
            return transfer(client, source, client, dest, copy)

        with self.assertRaisesRegex(VerificationError, "distinct"):
            compare(original, original, True)
        with self.assertRaisesRegex(VerificationError, "missing"):
            compare(original, promoted)
        total = sum(map(len, fixture.values()))
        self.assertEqual(compare(original, promoted, True), (4, total))
        self.assertEqual(compare(original, promoted, True), (4, total))

        key = "tenants/1/photo+1"
        client.put_object_tagging(
            Bucket=promoted,
            Key=key,
            Tagging={"TagSet": [{"Key": "kind", "Value": "changed"}]},
        )
        with self.assertRaisesRegex(VerificationError, "metadata or tags"):
            compare(original, promoted)
        client.put_object(Bucket=promoted, Key=key, Body=b"56789")
        with self.assertRaisesRegex(VerificationError, "bytes"):
            compare(original, promoted, True)
        client.delete_object(Bucket=promoted, Key="empty/")
        client.put_object(Bucket=promoted, Key="created", Body=b"added")
        with self.assertRaisesRegex(VerificationError, "extra"):
            compare(original, promoted, True)
        self.assertEqual(compare(promoted, recovered, True), (4, total + 5))
        self.assertEqual(compare(promoted, recovered), (4, total + 5))


if __name__ == "__main__":
    unittest.main()
