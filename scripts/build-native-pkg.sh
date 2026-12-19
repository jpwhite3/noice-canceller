#!/usr/bin/env bash
set -euo pipefail

# Builds the unified macOS 26/27 native installer (`dist/NoiceCanceller-0.2.0-arm64.pkg`)
# containing:
#   - /Applications/NoiceCanceller.app (native SwiftUI Liquid Glass shell + ControlWidget .appex + AppIntents)
#   - /Library/Audio/Plug-Ins/HAL/NoiceCancellerMic.driver (2ch CoreAudio HAL virtual microphone)
#
# Optional env vars:
#   APP_SIGN_IDENTITY   - Developer ID Application identity (default: ad-hoc "-")
#   PKG_SIGN_IDENTITY   - Developer ID Installer identity (optional; unsigned if unset)
#   REBUILD_RUST=1      - Force rebuild of target/release/libnoice_engine.a

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
DRIVER_DIR="${REPO_ROOT}/driver-macos"
MACOS_DIR="${REPO_ROOT}/macos"
BRANDING_RS="${REPO_ROOT}/crates/audio-engine/src/branding.rs"

extract_rust_const() {
  local name="$1"
  sed -n "s/^pub const ${name}: &str = \"\\([^\"]*\\)\";/\1/p" "${BRANDING_RS}" | head -n 1
}

APP_NAME="$(extract_rust_const APP_NAME)"
APP_BUNDLE_ID="com.noicecanceller.app.native"
APP_VERSION="0.2.0"
BUILD_NUMBER="$(git -C "${REPO_ROOT}" rev-list --count HEAD 2>/dev/null || echo 1)"
ARCH="$(uname -m)"
APP_SIGN_IDENTITY="${APP_SIGN_IDENTITY:--}"
# shellcheck source=/dev/null
source "${DRIVER_DIR}/config.env"

STATICLIB="${REPO_ROOT}/target/release/libnoice_engine.a"
if [[ "${REBUILD_RUST:-0}" == "1" || ! -f "${STATICLIB}" ]]; then
  echo "==> Building libnoice_engine.a (release, macOS 15.0+)..."
  MACOSX_DEPLOYMENT_TARGET=15.0 cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" -p engine-ffi --release
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/noice-canceller-native-pkg.XXXXXX")"
trap 'rm -rf "${WORK_DIR}"' EXIT

XCODE_SYM="${WORK_DIR}/xcode-sym"
XCODE_OBJ="${WORK_DIR}/xcode-obj"
echo "==> Building native ${APP_NAME}.app + ControlWidget .appex (Release, arm64)..."
xcodebuild \
  -project "${MACOS_DIR}/NoiceCanceller.xcodeproj" \
  -target NoiceCancellerApp \
  -configuration Release \
  CODE_SIGNING_ALLOWED=NO \
  CURRENT_PROJECT_VERSION="${BUILD_NUMBER}" \
  SYMROOT="${XCODE_SYM}" \
  OBJROOT="${XCODE_OBJ}" \
  build

BUILT_APP="${XCODE_SYM}/Release/NoiceCancellerApp.app"
if [[ ! -d "${BUILT_APP}" ]]; then
  echo "Expected built app not found at ${BUILT_APP}" >&2
  exit 1
fi

# Update CFBundleVersion cleanly to match git commit count.
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion ${BUILD_NUMBER}" "${BUILT_APP}/Contents/Info.plist"
if [[ -f "${BUILT_APP}/Contents/PlugIns/NoiceCancellerControls.appex/Contents/Info.plist" ]]; then
  /usr/libexec/PlistBuddy -c "Set :CFBundleVersion ${BUILD_NUMBER}" \
    "${BUILT_APP}/Contents/PlugIns/NoiceCancellerControls.appex/Contents/Info.plist"
fi

echo "==> Signing ${APP_NAME}.app (identity: ${APP_SIGN_IDENTITY})..."
SIGN_OPTS=(--force --sign "${APP_SIGN_IDENTITY}")
if [[ "${APP_SIGN_IDENTITY}" != "-" ]]; then
  SIGN_OPTS+=(--options runtime --timestamp)
fi
if [[ -d "${BUILT_APP}/Contents/PlugIns/NoiceCancellerControls.appex" ]]; then
  codesign "${SIGN_OPTS[@]}" \
    --entitlements "${MACOS_DIR}/Sources/NoiceCancellerControls/NoiceCancellerControls.entitlements" \
    "${BUILT_APP}/Contents/PlugIns/NoiceCancellerControls.appex"
fi
codesign "${SIGN_OPTS[@]}" \
  --entitlements "${MACOS_DIR}/Sources/NoiceCancellerApp/NoiceCancellerApp.entitlements" \
  "${BUILT_APP}"
codesign --verify --deep --verbose=1 "${BUILT_APP}"

# Also copy the fresh bundle to dist/NoiceCancellerNative.app for direct local testing.
mkdir -p "${REPO_ROOT}/dist"
rm -rf "${REPO_ROOT}/dist/NoiceCancellerNative.app"
cp -R "${BUILT_APP}" "${REPO_ROOT}/dist/NoiceCancellerNative.app"

DRIVER_BUILD_DIR="${WORK_DIR}/driver-build"
echo "==> Building ${DRIVER_NAME}.driver (no sudo)..."
BUILD_DIR="${DRIVER_BUILD_DIR}" "${DRIVER_DIR}/install.sh" --build-only
DRIVER_BUNDLE="${DRIVER_BUILD_DIR}/Release/${DRIVER_NAME}.driver"
if [[ ! -d "${DRIVER_BUNDLE}" ]]; then
  echo "Expected driver bundle not found at ${DRIVER_BUNDLE}" >&2
  exit 1
fi

APP_ROOT="${WORK_DIR}/app-root"
DRIVER_ROOT="${WORK_DIR}/driver-root"
DRIVER_SCRIPTS="${WORK_DIR}/driver-scripts"
RESOURCES_DIR="${WORK_DIR}/resources"
mkdir -p "${APP_ROOT}/Applications" "${DRIVER_ROOT}/Library/Audio/Plug-Ins/HAL" "${DRIVER_SCRIPTS}" "${RESOURCES_DIR}"

cp -R "${BUILT_APP}" "${APP_ROOT}/Applications/${APP_NAME}.app"
cp -R "${DRIVER_BUNDLE}" "${DRIVER_ROOT}/Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver"

make_non_relocatable_plist() {
  local root_dir="$1"
  local plist_path="$2"
  local bundle_rel="$3"
  local bundle_id="$4"
  pkgbuild --analyze --root "${root_dir}" "${plist_path}" >/dev/null
  if /usr/libexec/PlistBuddy -c "Print :0" "${plist_path}" >/dev/null 2>&1; then
    /usr/libexec/PlistBuddy -c "Set :0:BundleIsRelocatable false" "${plist_path}" 2>/dev/null \
      || /usr/libexec/PlistBuddy -c "Add :0:BundleIsRelocatable bool false" "${plist_path}"
  else
    cat > "${plist_path}" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<array>
  <dict>
    <key>BundleHasStrictIdentifier</key>
    <true/>
    <key>BundleIsRelocatable</key>
    <false/>
    <key>BundleIsVersionChecked</key>
    <true/>
    <key>BundleOverwriteAction</key>
    <string>upgrade</string>
    <key>RootRelativeBundlePath</key>
    <string>${bundle_rel}</string>
    <key>CFBundleIdentifier</key>
    <string>${bundle_id}</string>
  </dict>
</array>
</plist>
PLIST
  fi
}

APP_PLIST="${WORK_DIR}/app-component.plist"
DRIVER_PLIST="${WORK_DIR}/driver-component.plist"
make_non_relocatable_plist "${APP_ROOT}" "${APP_PLIST}" "Applications/${APP_NAME}.app" "${APP_BUNDLE_ID}"
make_non_relocatable_plist "${DRIVER_ROOT}" "${DRIVER_PLIST}" "Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver" "${PLUGIN_BUNDLE_ID}"

cat > "${DRIVER_SCRIPTS}/postinstall" <<EOF
#!/usr/bin/env bash
set -euo pipefail
chown -R root:wheel "/Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver"
killall -9 coreaudiod || true
exit 0
EOF
chmod 755 "${DRIVER_SCRIPTS}/postinstall"

APP_PKG="${WORK_DIR}/app.pkg"
DRIVER_PKG="${WORK_DIR}/driver.pkg"

echo "==> Building component packages..."
pkgbuild \
  --root "${APP_ROOT}" \
  --component-plist "${APP_PLIST}" \
  --identifier "${APP_BUNDLE_ID}" \
  --version "${APP_VERSION}" \
  --install-location "/" \
  "${APP_PKG}"

pkgbuild \
  --root "${DRIVER_ROOT}" \
  --component-plist "${DRIVER_PLIST}" \
  --scripts "${DRIVER_SCRIPTS}" \
  --identifier "${PLUGIN_BUNDLE_ID}" \
  --version "${APP_VERSION}" \
  --install-location "/" \
  "${DRIVER_PKG}"

cp "${REPO_ROOT}/LICENSE" "${RESOURCES_DIR}/LICENSE.txt"

cat > "${RESOURCES_DIR}/welcome.html" <<EOF
<!DOCTYPE html>
<html>
<head><meta charset="utf-8"><style>
  body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; font-size: 13px; color: #1f2937; line-height: 1.5; }
  h1 { font-size: 20px; margin-bottom: 6px; }
  code { background: #f3f4f6; padding: 1px 4px; border-radius: 3px; font-size: 12px; }
</style></head>
<body>
  <h1>Welcome to ${APP_NAME}</h1>
  <p>This installer sets up <strong>${APP_NAME}</strong> (v${APP_VERSION}, build ${BUILD_NUMBER}) — native SwiftUI menu-bar app powered by our local Rust AI audio engine.</p>
  <p>It installs two components:</p>
  <ul>
    <li><strong>${APP_NAME}.app</strong> in <code>/Applications</code> — native Liquid Glass app, live waveform, Shortcuts/Focus Filters, Control Center widget extension, and offline DeepFilterNet3 + RNNoise engines</li>
    <li><strong>${DEVICE_NAME}</strong> (<code>${DRIVER_NAME}.driver</code>) in <code>/Library/Audio/Plug-Ins/HAL/</code> — 2-channel virtual microphone visible to Zoom, Discord, Meet, and OBS</li>
  </ul>
  <p>CoreAudio will briefly restart at the end of installation so <strong>${DEVICE_NAME}</strong> appears immediately without rebooting.</p>
</body>
</html>
EOF

cat > "${RESOURCES_DIR}/conclusion.html" <<EOF
<!DOCTYPE html>
<html>
<head><meta charset="utf-8"><style>
  body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; font-size: 13px; color: #1f2937; line-height: 1.5; }
  h1 { font-size: 20px; margin-bottom: 6px; }
  code { background: #f3f4f6; padding: 1px 4px; border-radius: 3px; font-size: 12px; }
</style></head>
<body>
  <h1>${APP_NAME} is ready</h1>
  <ol>
    <li>Open <strong>${APP_NAME}</strong> from <code>/Applications</code> (or Spotlight).</li>
    <li>Grant macOS microphone permission when prompted.</li>
    <li>In Zoom, Discord, Google Meet, or OBS, select <strong>${DEVICE_NAME}</strong> as your microphone.</li>
  </ol>
  <p><strong>Tips:</strong></p>
  <ul>
    <li>Tap <code>Ctrl+Option+B</code> anywhere to toggle bypass, or <strong>hold</strong> it (or the waveform) to preview raw mic audio (A/B).</li>
    <li>Right-click the live waveform icon in the menu bar for quick toggles and <code>Quit (⌘Q)</code>.</li>
    <li>Look for <strong>NoiceCanceller</strong> actions in Shortcuts, Focus Filters, and (when signed with an Apple Developer team) Control Center.</li>
  </ul>
  <p>Everything runs locally on your Mac — no account, no cloud, GPLv3 open source.</p>
</body>
</html>
EOF

DIST_XML="${WORK_DIR}/distribution.xml"
cat > "${DIST_XML}" <<EOF
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
  <title>${APP_NAME} ${APP_VERSION}</title>
  <options customize="always" require-scripts="false" hostArchitectures="${ARCH}"/>
  <welcome file="welcome.html" mime-type="text/html"/>
  <license file="LICENSE.txt" mime-type="text/plain"/>
  <conclusion file="conclusion.html" mime-type="text/html"/>
  <choices-outline>
    <line choice="app"/>
    <line choice="driver"/>
  </choices-outline>
  <choice id="app" title="${APP_NAME} App" description="Installs native ${APP_NAME}.app (with Control Center widgets &amp; App Intents) into /Applications." visible="true" enabled="false" selected="true">
    <pkg-ref id="${APP_BUNDLE_ID}"/>
  </choice>
  <choice id="driver" title="${DEVICE_NAME} Virtual Driver" description="Installs ${DRIVER_NAME}.driver into /Library/Audio/Plug-Ins/HAL/ and reloads CoreAudio." visible="true" selected="true">
    <pkg-ref id="${PLUGIN_BUNDLE_ID}"/>
  </choice>
  <pkg-ref id="${APP_BUNDLE_ID}" version="${APP_VERSION}" onConclusion="none">app.pkg</pkg-ref>
  <pkg-ref id="${PLUGIN_BUNDLE_ID}" version="${APP_VERSION}" onConclusion="none">driver.pkg</pkg-ref>
</installer-gui-script>
EOF

OUT_PKG="${REPO_ROOT}/dist/${APP_NAME}-${APP_VERSION}-${ARCH}.pkg"
rm -f "${OUT_PKG}"

PRODUCTBUILD_ARGS=(
  --distribution "${DIST_XML}"
  --resources "${RESOURCES_DIR}"
  --package-path "${WORK_DIR}"
)
if [[ -n "${PKG_SIGN_IDENTITY:-}" ]]; then
  PRODUCTBUILD_ARGS+=(--sign "${PKG_SIGN_IDENTITY}")
fi
PRODUCTBUILD_ARGS+=("${OUT_PKG}")

echo "==> Building distribution installer ${OUT_PKG}..."
productbuild "${PRODUCTBUILD_ARGS[@]}"

echo "==> Verifying installer structure..."
pkgutil --check-signature "${OUT_PKG}" || true
shasum -a 256 "${OUT_PKG}"

echo "==> Installer ready: ${OUT_PKG}"
