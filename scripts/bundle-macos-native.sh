#!/usr/bin/env bash
set -euo pipefail

# Builds the native macOS 27 SwiftUI shell (`NoiceCancellerNative.app`) linked
# against `target/release/libnoice_engine.a`, ready to run side-by-side with Option A.

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="NoiceCancellerNative"
DIST_DIR="${REPO_ROOT}/dist"
APP_BUNDLE="${DIST_DIR}/${APP_NAME}.app"
CONTENTS="${APP_BUNDLE}/Contents"
MACOS_DIR="${CONTENTS}/MacOS"
RESOURCES_DIR="${CONTENTS}/Resources"
STATICLIB="${REPO_ROOT}/target/release/libnoice_engine.a"
ICON_SRC="${REPO_ROOT}/assets/AppIcon.icns"

if [[ ! -f "${STATICLIB}" ]]; then
    echo "==> Building libnoice_engine.a (release, macOS 15.0+)..."
    MACOSX_DEPLOYMENT_TARGET=15.0 cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" -p engine-ffi --release
fi

echo "==> Building native SwiftUI host app (release)..."
swift build --package-path "${REPO_ROOT}/macos" -c release
BIN_PATH="$(swift build --package-path "${REPO_ROOT}/macos" -c release --show-bin-path)/NoiceCancellerApp"

echo "==> Assembling ${APP_BUNDLE}..."
rm -rf "${APP_BUNDLE}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"
cp "${BIN_PATH}" "${MACOS_DIR}/NoiceCancellerApp"
chmod +x "${MACOS_DIR}/NoiceCancellerApp"

if [[ -f "${ICON_SRC}" ]]; then
    cp "${ICON_SRC}" "${RESOURCES_DIR}/AppIcon.icns"
fi

for model_file in "${REPO_ROOT}/models"/DeepFilterNet3*.tar.gz; do
    if [[ -f "${model_file}" ]]; then
        echo "==> Bundling model $(basename "${model_file}")..."
        cp "${model_file}" "${RESOURCES_DIR}/"
    fi
done

BUILD_NUMBER="$(git -C "${REPO_ROOT}" rev-list --count HEAD 2>/dev/null || echo 1)"

cat > "${CONTENTS}/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>NoiceCanceller</string>
    <key>CFBundleExecutable</key>
    <string>NoiceCancellerApp</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.noicecanceller.app.native</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>NoiceCanceller</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.2.0</string>
    <key>CFBundleVersion</key>
    <string>${BUILD_NUMBER}</string>
    <key>LSMinimumSystemVersion</key>
    <string>15.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSMicrophoneUsageDescription</key>
    <string>NoiceCanceller needs microphone access to remove background noise in real time.</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

plutil -lint "${CONTENTS}/Info.plist"
echo "==> Ad-hoc signing ${APP_BUNDLE}..."
codesign --force --deep --sign - "${APP_BUNDLE}"
codesign --verify --verbose=1 "${APP_BUNDLE}"
echo "==> Native app ready: ${APP_BUNDLE}"
