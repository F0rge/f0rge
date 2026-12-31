"""Audit the complete frozen Marrow production dependency set.

Remove the temporary CVE-2026-137940 exception when upgrading Pillow.
https://github.com/advisories/GHSA-rr9w-vmjp-9cg9
"""

from __future__ import annotations

import json
import re
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

BACKEND = Path(__file__).resolve().parent
SHARED = BACKEND.parents[2] / "libs" / "backend"
SOURCES = [
    BACKEND / "app",
    BACKEND / "scripts",
    BACKEND / "migrations",
    *(SHARED / name / "src" for name in ("storage", "db", "core", "testing")),
]
ADVISORY = "CVE-2026-137940"
GHSA = "GHSA-rr9w-vmjp-9cg9"


def pillow_metadata() -> dict:
    with urllib.request.urlopen("https://pypi.org/pypi/pillow/json", timeout=15) as response:
        return json.load(response)


def check_exception(requirements: str, sources: list[Path]) -> bool:
    # The exception is for one exact production pin. Keep normal auditing for every other version.
    pins = [
        line.strip()
        for line in requirements.splitlines()
        if re.match(r"(?i)^\s*pillow(?:\s|[=<>!~@;\[])", line)
    ]
    if pins != ["pillow==13.0.0"]:
        return False

    # Marrow uses Image and ImageOps for resizing, never the affected arithmetic module.
    for root in sources:
        if not root.is_dir():
            raise SystemExit(f"Cannot check Pillow use under {root}")
        for path in root.rglob("*.py"):
            if re.search(r"ImageMath|_imagingmath|from\s+PIL\s+import\s*\*", path.read_text()):
                raise SystemExit(f"ImageMath use in {path} invalidates the {ADVISORY} exception")

    project = pillow_metadata()
    if project["info"]["version"] != "13.0.0" or not any(
        item["id"] == GHSA
        and ADVISORY in item["aliases"]
        and item["fixed_in"] == []
        and item["withdrawn"] is None
        for item in project["vulnerabilities"]
    ):
        raise SystemExit(f"Recheck Pillow and remove the {ADVISORY} exception before releasing.")

    return True


def audit(requirements: Path) -> int:
    allow_pillow = check_exception(requirements.read_text(), SOURCES)
    command = [
        "uvx",
        "pip-audit",
        "-r",
        str(requirements),
        "--no-deps",
        "--disable-pip",
        "--strict",
    ]
    if not allow_pillow:
        return subprocess.run(command).returncode

    # A CLI ignore flag would also suppress the same advisory on any other package.
    # Inspect the complete report and allow only this one finding.
    result = subprocess.run([*command, "--format=json"], stdout=subprocess.PIPE, text=True)
    if result.returncode not in (0, 1) or not result.stdout:
        return result.returncode or 1
    dependencies = json.loads(result.stdout)["dependencies"]
    findings = []
    for package in dependencies:
        if "skip_reason" in package:
            print(f"Skipped dependency: {package['name']}", file=sys.stderr)
            return 1
        for vulnerability in package["vulns"]:
            finding = (package["name"], package["version"], vulnerability["id"])
            print(*finding, "fixes:", vulnerability["fix_versions"])
            findings.append((*finding, vulnerability["aliases"], vulnerability["fix_versions"]))

    if result.returncode != 1 or findings != [("pillow", "13.0.0", ADVISORY, [GHSA], [])]:
        print(
            "Unexpected audit results. Review the findings and Pillow exception.", file=sys.stderr
        )
        return 1
    print(f"Temporary exception: Pillow 13.0.0 {ADVISORY}. No ImageMath use or published fix.")
    return 0


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as work:
        requirements = Path(work) / "requirements.txt"
        subprocess.run(
            [
                "uv",
                "export",
                "--frozen",
                "--no-dev",
                "--no-hashes",
                "--no-emit-local",
                "-o",
                str(requirements),
            ],
            cwd=BACKEND,
            stdout=subprocess.DEVNULL,
            check=True,
        )
        sys.exit(audit(requirements))
