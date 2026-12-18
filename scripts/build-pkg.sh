#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
BRANDING_RS="${REPO_ROOT}/crates/audio-engine/src/branding.rs"
WORKSPACE_TOML="${REPO_ROOT}/Cargo.toml"
DRIVER_DIR="${REPO_ROOT}/driver-macos"

extract_rust_const() {
  local name="$1"
  sed -n "s/^pub const ${name}: &str = \"\\([^\"]*\\)\";/\1/p" "${BRANDING_RS}" | head -n 1
}

APP_NAME="$(extract_rust_const APP_NAME)"
APP_BUNDLE_ID="$(extract_rust_const APP_BUNDLE_ID)"
APP_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${WORKSPACE_TOML}" | head -n 1)"
BUILD_NUMBER="$(git -C "${REPO_ROOT}" rev-list --count HEAD 2>/dev/null || echo "${APP_VERSION}")"
# shellcheck source=/dev/null
source "${DRIVER_DIR}/config.env"

if [[ -z "${APP_NAME}" || -z "${APP_BUNDLE_ID}" || -z "${APP_VERSION}" ]]; then
  echo "Failed to read APP_NAME, APP_BUNDLE_ID, or version from project metadata" >&2
  exit 1
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/noice-canceller-pkg.XXXXXX")"
trap 'rm -rf "${WORK_DIR}"' EXIT

echo "==> Building ${APP_NAME}.app..."
"${SCRIPT_DIR}/bundle-macos.sh"

DRIVER_BUILD_DIR="${WORK_DIR}/driver-build"
echo "==> Building ${DRIVER_NAME}.driver (no sudo)..."
BUILD_DIR="${DRIVER_BUILD_DIR}" "${DRIVER_DIR}/install.sh" --build-only

APP_BUNDLE="${REPO_ROOT}/dist/${APP_NAME}.app"
DRIVER_BUNDLE="${DRIVER_BUILD_DIR}/Release/${DRIVER_NAME}.driver"

if [[ ! -d "${APP_BUNDLE}" ]]; then
  echo "Expected app bundle not found at ${APP_BUNDLE}" >&2
  exit 1
fi
if [[ ! -d "${DRIVER_BUNDLE}" ]]; then
  echo "Expected driver bundle not found at ${DRIVER_BUNDLE}" >&2
  exit 1
fi

APP_ROOT="${WORK_DIR}/app-root"
DRIVER_ROOT="${WORK_DIR}/driver-root"
DRIVER_SCRIPTS="${WORK_DIR}/driver-scripts"
RESOURCES_DIR="${WORK_DIR}/resources"
mkdir -p "${APP_ROOT}/Applications" "${DRIVER_ROOT}/Library/Audio/Plug-Ins/HAL" "${DRIVER_SCRIPTS}" "${RESOURCES_DIR}"

cp -R "${APP_BUNDLE}" "${APP_ROOT}/Applications/${APP_NAME}.app"
cp -R "${DRIVER_BUNDLE}" "${DRIVER_ROOT}/Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver"

# Component plists disable BundleIsRelocatable so macOS Installer always targets
# /Applications and /Library/Audio/Plug-Ins/HAL instead of an existing build copy.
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

# Post-install script reloads CoreAudio so the virtual mic appears immediately.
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
  <p>This installer sets up <strong>${APP_NAME}</strong> (v${APP_VERSION}, build ${BUILD_NUMBER}) for local, low-latency AI noise cancellation on macOS.</p>
  <p>It installs two components:</p>
  <ul>
    <li><strong>${APP_NAME}.app</strong> in <code>/Applications</code> — menu-bar app with bundled DeepFilterNet3 models</li>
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
  <p><strong>Tip:</strong> Press <code>Ctrl+Option+B</code> anywhere to toggle bypass, or right-click the menu-bar icon.</p>
  <p>Everything runs locally on your Mac — no account, no cloud, GPLv3 open source.</p>
</body>
</html>
EOF

DIST_XML="${WORK_DIR}/distribution.xml"
ARCH="$(uname -m)"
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
  <choice id="app" title="${APP_NAME} App" description="Installs ${APP_NAME}.app into /Applications." visible="true" enabled="false" selected="true">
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

echo "==> Building distribution installer ${OUT_PKG}..."
productbuild \
  --distribution "${DIST_XML}" \
  --resources "${RESOURCES_DIR}" \
  --package-path "${WORK_DIR}" \
  "${OUT_PKG}"

echo "==> Verifying installer structure..."
pkgutil --check-signature "${OUT_PKG}" || true
shasum -a 256 "${OUT_PKG}"

echo "==> Installer ready: ${OUT_PKG}"
