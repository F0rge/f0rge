#!/usr/bin/env bash
# Runs swift with Xcode's toolchain when DEVELOPER_DIR is unset: the Command Line Tools lack the Testing module.
set -euo pipefail
xcode=/Applications/Xcode.app/Contents/Developer
if [[ -z "${DEVELOPER_DIR:-}" && -d "$xcode" ]]; then export DEVELOPER_DIR="$xcode"; fi
exec swift "$@"
