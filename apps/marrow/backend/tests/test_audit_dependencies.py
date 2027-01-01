from __future__ import annotations

import json
from pathlib import Path
from unittest.mock import patch

import pytest

import audit_dependencies as audit


@pytest.fixture
def release() -> dict:
    return {
        "info": {"version": "13.0.0"},
        "vulnerabilities": [
            {
                "id": "GHSA-rr9w-vmjp-9cg9",
                "aliases": ["CVE-2026-137940"],
                "fixed_in": [],
                "withdrawn": None,
            }
        ],
    }


def test_only_the_approved_pin_gets_the_exception(tmp_path: Path, release: dict) -> None:
    (tmp_path / "photos.py").write_text("from PIL import Image, ImageOps")
    with patch.object(audit, "pillow_metadata", return_value=release) as metadata:
        assert audit.check_exception("pillow==13.0.0\n", [tmp_path])
        for other in (
            "pillow==12.2.0",
            "pillow==13.1.0",
            "pillow-heif==1.3.0",
            "pillow==13.0.0\npillow==12.0.0",
        ):
            assert not audit.check_exception(other, [tmp_path])
        metadata.assert_called_once()


@pytest.mark.parametrize("change", ["new_release", "fixed", "unlisted", "withdrawn"])
def test_exception_expires_on_release_or_advisory_change(
    tmp_path: Path, release: dict, change: str
) -> None:
    if change == "new_release":
        release["info"]["version"] = "13.1.0"
    elif change == "fixed":
        release["vulnerabilities"][0]["fixed_in"] = ["13.0.1"]
    elif change == "unlisted":
        release["vulnerabilities"] = []
    else:
        release["vulnerabilities"][0]["withdrawn"] = "2027-01-02"
    with patch.object(audit, "pillow_metadata", return_value=release):
        with pytest.raises(SystemExit, match="Pillow"):
            audit.check_exception("pillow==13.0.0", [tmp_path])


@pytest.mark.parametrize(
    "code",
    [
        "from PIL import ImageMath as maths",
        "import PIL._imagingmath",
        "importlib.import_module('PIL.ImageMath')",
        "from PIL import *",
    ],
)
def test_detects_new_use_in_a_shared_module(tmp_path: Path, code: str, release: dict) -> None:
    nested = tmp_path / "lib"
    nested.mkdir()
    (nested / "photos.py").write_text(code)
    with patch.object(audit, "pillow_metadata", return_value=release):
        with pytest.raises(SystemExit, match="ImageMath"):
            audit.check_exception("pillow==13.0.0", [tmp_path])


@pytest.mark.parametrize(
    "change",
    [
        "approved",
        "other_package_same_id",
        "other_package_same_alias",
        "other_version",
        "other_advisory",
        "fix_available",
        "skipped_dependency",
        "omitted_dependency",
        "duplicate_dependency",
        "wrong_dependency_version",
        "malformed_vulns",
        "malformed_finding",
        "empty_output",
        "unexpected_exit",
    ],
)
def test_audit_accepts_only_the_exact_finding(tmp_path: Path, release: dict, change: str) -> None:
    req = tmp_path / "prod.txt"
    req.write_text("pillow==13.0.0\nother==1.0\n")
    finding = {"id": audit.ADVISORY, "aliases": [audit.GHSA], "fix_versions": []}
    pillow = {"name": "pillow", "version": "13.0.0", "vulns": [finding]}
    other = {"name": "other", "version": "1.0", "vulns": []}
    if change == "other_package_same_id":
        other["vulns"].append(finding)
    elif change == "other_package_same_alias":
        other["vulns"].append({**finding, "id": "GHSA-other", "aliases": [audit.ADVISORY]})
    elif change == "other_version":
        pillow["version"] = "12.2.0"
    elif change == "other_advisory":
        pillow["vulns"].append({**finding, "id": "CVE-OTHER"})
    elif change == "fix_available":
        finding["fix_versions"] = ["13.0.1"]
    elif change == "skipped_dependency":
        other["skip_reason"] = "lookup failed"
    elif change == "wrong_dependency_version":
        other["version"] = "2.0"
    elif change == "malformed_vulns":
        other["vulns"] = {}
    elif change == "malformed_finding":
        other["vulns"] = [None]
    packages = [pillow, other]
    if change == "omitted_dependency":
        packages.pop()
    elif change == "duplicate_dependency":
        packages.append(other)
    report = json.dumps({"dependencies": packages})
    with (
        patch.object(audit, "pillow_metadata", return_value=release),
        patch.object(audit.subprocess, "run") as run,
    ):
        run.return_value.returncode = 2 if change == "unexpected_exit" else 1
        run.return_value.stdout = "" if change == "empty_output" else report
        assert (audit.audit(req) == 0) == (change == "approved")
        command = run.call_args.args[0]
        assert "--ignore-vuln" not in command
        assert "--progress-spinner=off" in command
        assert "--strict" in command
        assert str(req) in command
        assert "other==1.0" in req.read_text()


def test_upgraded_pin_uses_unmodified_audit(tmp_path: Path) -> None:
    req = tmp_path / "prod.txt"
    req.write_text("pillow==13.1.0\n")
    with patch.object(audit.subprocess, "run") as run:
        for code in (0, 1, 2):
            run.return_value.returncode = code
            assert audit.audit(req) == code
            assert "--ignore-vuln" not in run.call_args.args[0]


def test_no_waiver_without_live_metadata(tmp_path: Path) -> None:
    with patch.object(audit, "pillow_metadata", side_effect=TimeoutError):
        with pytest.raises(TimeoutError):
            audit.check_exception("pillow==13.0.0", [tmp_path])


def test_applicable_pins_respect_environment_markers() -> None:
    assert audit.applicable_pins(
        "# production dependencies\npillow==13.0.0\n"
        "Other_name==1.0 ; python_version >= '3.11'\n"
        "excluded==1.0 ; python_version < '3.11'\n"
    ) == {("pillow", "13.0.0"): 1, ("other-name", "1.0"): 1}
