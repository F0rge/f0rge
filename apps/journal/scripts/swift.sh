#!/usr/bin/env bash
# Runs swift in the package directory, from any working directory, with Xcode's toolchain when
# DEVELOPER_DIR is unset: the Command Line Tools lack the Testing module.
set -euo pipefail
cd "$(dirname "$0")/.."
xcode=/Applications/Xcode.app/Contents/Developer
if [[ -z "${DEVELOPER_DIR:-}" && -d "$xcode" ]]; then export DEVELOPER_DIR="$xcode"; fi
exec swift "$@"
