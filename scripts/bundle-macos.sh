#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
BRANDING_RS="${REPO_ROOT}/crates/audio-engine/src/branding.rs"
WORKSPACE_TOML="${REPO_ROOT}/Cargo.toml"

extract_rust_const() {
  local name="$1"
  sed -n "s/^pub const ${name}: &str = \"\\([^\"]*\\)\";/\1/p" "${BRANDING_RS}" | head -n 1
}

APP_NAME="$(extract_rust_const APP_NAME)"
APP_BUNDLE_ID="$(extract_rust_const APP_BUNDLE_ID)"
APP_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${WORKSPACE_TOML}" | head -n 1)"
BUILD_NUMBER="$(git -C "${REPO_ROOT}" rev-list --count HEAD 2>/dev/null || echo "${APP_VERSION}")"

if [[ -z "${APP_NAME}" || -z "${APP_BUNDLE_ID}" || -z "${APP_VERSION}" ]]; then
  echo "Failed to read APP_NAME, APP_BUNDLE_ID, or version from project metadata" >&2
  exit 1
fi

echo "==> Building ${APP_NAME} (release)..."
cargo build --release -p app --manifest-path "${WORKSPACE_TOML}"

BIN_PATH="${REPO_ROOT}/target/release/app"
if [[ ! -x "${BIN_PATH}" ]]; then
  echo "Expected built binary not found at ${BIN_PATH}" >&2
  exit 1
fi

DIST_DIR="${REPO_ROOT}/dist"
APP_BUNDLE="${DIST_DIR}/${APP_NAME}.app"
CONTENTS_DIR="${APP_BUNDLE}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"

rm -rf "${APP_BUNDLE}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"

cp "${BIN_PATH}" "${MACOS_DIR}/${APP_NAME}"
chmod +x "${MACOS_DIR}/${APP_NAME}"

ICON_SRC="${REPO_ROOT}/assets/AppIcon.icns"
ICON_PLIST_ENTRY=""
if [[ -f "${ICON_SRC}" ]]; then
  echo "==> Bundling app icon AppIcon.icns..."
  cp "${ICON_SRC}" "${RESOURCES_DIR}/AppIcon.icns"
  ICON_PLIST_ENTRY=$'  <key>CFBundleIconFile</key>\n  <string>AppIcon</string>'
fi

MODELS_SRC_DIR="${REPO_ROOT}/models"
for model in DeepFilterNet3_ll_onnx.tar.gz DeepFilterNet3_onnx.tar.gz; do
  model_src="${MODELS_SRC_DIR}/${model}"
  if [[ -f "${model_src}" ]]; then
    echo "==> Bundling model ${model}..."
    cp "${model_src}" "${RESOURCES_DIR}/${model}"
  else
    echo "WARNING: Model not found at ${model_src}; standalone bundle will omit ${model} (run scripts/fetch-models.sh)." >&2
  fi
done

cat > "${CONTENTS_DIR}/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>${APP_NAME}</string>
  <key>CFBundleExecutable</key>
  <string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key>
  <string>${APP_BUNDLE_ID}</string>
${ICON_PLIST_ENTRY}
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${APP_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${APP_VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${BUILD_NUMBER}</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSMicrophoneUsageDescription</key>
  <string>${APP_NAME} captures audio from your selected microphone to suppress background noise in real time.</string>
</dict>
</plist>
EOF

echo "==> Validating Info.plist..."
plutil -lint "${CONTENTS_DIR}/Info.plist"

echo "==> Ad-hoc signing ${APP_BUNDLE}..."
codesign --force --deep --sign - "${APP_BUNDLE}"

echo "==> Verifying signature..."
codesign --verify --deep --strict "${APP_BUNDLE}"

echo "==> Bundle ready: ${APP_BUNDLE}"
