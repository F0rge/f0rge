#!/usr/bin/env bash
# Builds Nib.app and installs it in ~/Applications, where Spotlight, Launchpad and Raycast find it.
# Not for CI: it writes into the user's home folder.
set -euo pipefail
cd "$(dirname "$0")/.."

scripts/bundle.sh

dest="$HOME/Applications/Nib.app"
mkdir -p "$HOME/Applications"
# Quit a running copy first; `is running` does not launch the app.
osascript -e 'if application id "com.f0rge.nib" is running then tell application id "com.f0rge.nib" to quit' 2>/dev/null || true
# Copy beside the old app, then swap, so a failed copy leaves the old one in place.
rm -rf "$dest.new"
ditto build/Nib.app "$dest.new"
rm -rf "$dest"
mv "$dest.new" "$dest"
echo "Installed $dest"
