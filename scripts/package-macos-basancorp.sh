#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

SIGN_IDENTITY="${BASANCORP_SIGN_IDENTITY:-Developer ID Application: BASAN CORPORATION (JFT5TLZ3HK)}"
TARGET_ARCH="${MACOS_TARGET_ARCH:-aarch64-apple-darwin}"
VERSION="$(grep -m1 '^version' Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')"

if ! xcrun -sdk macosx -f metal >/dev/null 2>&1; then
  echo "Error: Apple 'metal' shader compiler not found (xcrun -sdk macosx -f metal failed)." >&2
  echo "Install Xcode from the App Store and run: sudo xcode-select -s /Applications/Xcode.app/Contents/Developer" >&2
  exit 1
fi

if ! security find-identity -v -p codesigning | grep -q "$SIGN_IDENTITY"; then
  echo "Error: Signing identity not found in Keychain: $SIGN_IDENTITY" >&2
  exit 1
fi

echo "==> Building release binaries ($TARGET_ARCH)..."
cargo build --release --target "$TARGET_ARCH" --bin zagi-call
cargo build --release --target "$TARGET_ARCH" -p zalo-app --bin zagi-call-mcp

APP_DIR="dist/ZagiCall.app"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources" "$APP_DIR/Contents/Frameworks"

BIN="$APP_DIR/Contents/MacOS/zagi-call"
cp "target/$TARGET_ARCH/release/zagi-call" "$BIN"
cp "target/$TARGET_ARCH/release/zagi-call-mcp" "$APP_DIR/Contents/MacOS/zagi-call-mcp"
cp assets/zagi-call.png "$APP_DIR/Contents/Resources/zagi-call.png"

ICONSET="dist/Zagi Call.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
for sz in 16 32 128 256 512; do
  sips -z "$sz" "$sz" assets/zagi-call.png --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
  sz2=$((sz * 2))
  sips -z "$sz2" "$sz2" assets/zagi-call.png --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP_DIR/Contents/Resources/ZagiCall.icns"
rm -rf "$ICONSET"

OPUS_DYLIB="$(otool -L "$BIN" | awk '/libopus.*\.dylib/ {print $1; exit}')"
if [ -n "$OPUS_DYLIB" ] && [ -f "$OPUS_DYLIB" ]; then
  OPUS_NAME="$(basename "$OPUS_DYLIB")"
  cp -L "$OPUS_DYLIB" "$APP_DIR/Contents/Frameworks/$OPUS_NAME"
  chmod 755 "$APP_DIR/Contents/Frameworks/$OPUS_NAME"
  install_name_tool -id "@executable_path/../Frameworks/$OPUS_NAME" "$APP_DIR/Contents/Frameworks/$OPUS_NAME"
  install_name_tool -change "$OPUS_DYLIB" "@executable_path/../Frameworks/$OPUS_NAME" "$BIN"
fi

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Zagi Call</string>
  <key>CFBundleDisplayName</key><string>Zagi Call</string>
  <key>CFBundleIdentifier</key><string>com.basancorp.ZagiCall</string>
  <key>CFBundleExecutable</key><string>zagi-call</string>
  <key>CFBundleIconFile</key><string>ZagiCall</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>NSHumanReadableCopyright</key><string>Copyright © 2026 Basancorp. All rights reserved.</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Zagi Call uses your microphone for 1-1 and group calls.</string>
  <key>NSCameraUsageDescription</key><string>Zagi Call uses your camera for video calls.</string>
  <key>NSScreenCaptureUsageDescription</key><string>Zagi Call records your screen to share it during 1-1 and group calls.</string>
</dict>
</plist>
EOF

echo "==> Signing $APP_DIR with '$SIGN_IDENTITY' (Hardened Runtime + mic/camera entitlements)..."
codesign --force --deep --options runtime --timestamp \
  --entitlements packaging/macos/entitlements.plist \
  --sign "$SIGN_IDENTITY" "$APP_DIR"

echo "==> Verifying signature..."
codesign --verify --deep --strict --verbose=2 "$APP_DIR"
spctl --assess --type execute --verbose=2 "$APP_DIR" || true

echo "==> Done: $APP_DIR"
