#!/usr/bin/env bash
# Builds a release Journal.app in apps/journal/build, ad-hoc signed, for running on this Mac.
set -euo pipefail
cd "$(dirname "$0")/.."

# The one version source is JournalCore.version.
version=$(sed -n 's/.*static let version = "\(.*\)".*/\1/p' Sources/JournalCore/JournalCore.swift)
[[ -n "$version" ]] || { echo "JournalCore.version not found" >&2; exit 1; }

scripts/swift.sh build -c release
bin=$(scripts/swift.sh build -c release --show-bin-path)

app=build/Journal.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$bin/Journal" "$app/Contents/MacOS/Journal"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>com.f0rge.journal</string>
  <key>CFBundleName</key><string>Journal</string>
  <key>CFBundleDisplayName</key><string>Journal</string>
  <key>CFBundleExecutable</key><string>Journal</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSCameraUsageDescription</key><string>Journal uses the camera to photograph journal pages.</string>
</dict>
</plist>
PLIST
codesign --force --deep -s - "$app"
echo "Built $PWD/$app ($version)"
