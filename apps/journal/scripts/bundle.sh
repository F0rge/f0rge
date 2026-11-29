#!/usr/bin/env bash
# Builds a release Nib.app in apps/journal/build, signed with the hardened runtime, for running on this Mac.
# Signs ad-hoc by default. An ad-hoc signature changes with every build, so macOS asks for Keychain access
# again; set CODESIGN_IDENTITY to a stable local identity (`security find-identity -p codesigning`) to avoid that.
# No entitlements: spawning the reader CLIs and outgoing network need none, and Continuity Camera hands
# over images without the app opening the camera.
set -euo pipefail
cd "$(dirname "$0")/.."

# The one version source is JournalCore.version.
version=$(sed -n 's/.*static let version = "\(.*\)".*/\1/p' Sources/JournalCore/JournalCore.swift)
[[ -n "$version" && "$version" != *$'\n'* ]] || { echo "expected exactly one JournalCore.version" >&2; exit 1; }

scripts/swift.sh build -c release
bin=$(scripts/swift.sh build -c release --show-bin-path)

app=build/Nib.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
# The app is called Nib; the SwiftPM executable, bundle id and data folder keep the name Journal.
cp "$bin/Journal" "$app/Contents/MacOS/Journal"
# Icon Composer document -> Assets.car (read by macOS 26 and 14/15) plus a fallback AppIcon.icns.
# Absolute paths: actool's daemon resolves relative ones against its own working directory.
mkdir -p "$app/Contents/Resources"
DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}" xcrun actool "$PWD/Resources/AppIcon.icon" \
  --compile "$PWD/$app/Contents/Resources" --app-icon AppIcon --platform macosx --minimum-deployment-target 14.0 \
  --output-partial-info-plist /dev/null --output-format human-readable-text
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>com.f0rge.journal</string>
  <key>CFBundleName</key><string>Nib</string>
  <key>CFBundleDisplayName</key><string>Nib</string>
  <key>CFBundleExecutable</key><string>Journal</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleIconName</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSCameraUsageDescription</key><string>Nib uses the camera to photograph journal pages.</string>
</dict>
</plist>
PLIST
codesign --force --options runtime -s "${CODESIGN_IDENTITY:--}" "$app"
echo "Built $PWD/$app ($version)"
