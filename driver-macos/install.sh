#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/config.env"

BUILD_ONLY=false
for arg in "$@"; do
  case "${arg}" in
    --build-only)
      BUILD_ONLY=true
      ;;
    *)
      echo "Usage: $0 [--build-only]" >&2
      exit 1
      ;;
  esac
done

ARCH="$(uname -m)"
case "${ARCH}" in
  arm64|x86_64) ;;
  *)
    echo "Unsupported architecture: ${ARCH}" >&2
    exit 1
    ;;
esac

BUILD_DIR="${BUILD_DIR:-${SCRIPT_DIR}/build}"
DERIVED_DATA="${BUILD_DIR}/DerivedData"
PRODUCTS_DIR="${BUILD_DIR}/Release"
BUNDLE_PATH="${PRODUCTS_DIR}/${DRIVER_NAME}.driver"
INSTALL_DIR="/Library/Audio/Plug-Ins/HAL"
INSTALL_PATH="${INSTALL_DIR}/${DRIVER_NAME}.driver"
XCCONFIG_PATH="${BUILD_DIR}/generated.xcconfig"

rm -rf "${BUILD_DIR}"
mkdir -p "${BUILD_DIR}" "${PRODUCTS_DIR}"

# Escape spaces for xcconfig GCC_PREPROCESSOR_DEFINITIONS values.
esc_xcconfig_str() {
  local s="$1"
  s="${s//\\/\\\\}"
  s="${s//\"/\\\"}"
  s="${s// /\\ }"
  printf '%s' "${s}"
}

DRIVER_NAME_ESC="$(esc_xcconfig_str "${DRIVER_NAME}")"
DEVICE_NAME_ESC="$(esc_xcconfig_str "${DEVICE_NAME}")"
BUNDLE_ID_ESC="$(esc_xcconfig_str "${PLUGIN_BUNDLE_ID}")"
DEVICE_UID_ESC="$(esc_xcconfig_str "${DEVICE_UID}")"
BOX_UID_ESC="$(esc_xcconfig_str "${PLUGIN_BUNDLE_ID}.box")"
DEVICE2_UID_ESC="$(esc_xcconfig_str "${DEVICE_UID}.mirror")"
MODEL_UID_ESC="$(esc_xcconfig_str "${PLUGIN_BUNDLE_ID}.model")"
MANUFACTURER_ESC="$(esc_xcconfig_str "${MANUFACTURER_NAME}")"

# Comma-separated sample rates without spaces form a single preprocessor token.
SAMPLE_RATES_COMPACT="${SAMPLE_RATES// /}"

cat > "${XCCONFIG_PATH}" <<EOF
PRODUCT_NAME = ${DRIVER_NAME}
PRODUCT_BUNDLE_IDENTIFIER = ${PLUGIN_BUNDLE_ID}
GCC_PREPROCESSOR_DEFINITIONS = \$(inherited) DEBUG=0 kHas_Driver_Name_Format=false kDriver_Name=\"${DRIVER_NAME_ESC}\" kDevice_Name=\"${DEVICE_NAME_ESC}\" kPlugIn_BundleID=\"${BUNDLE_ID_ESC}\" kDevice_UID=\"${DEVICE_UID_ESC}\" kBox_UID=\"${BOX_UID_ESC}\" kDevice2_UID=\"${DEVICE2_UID_ESC}\" kDevice_ModelUID=\"${MODEL_UID_ESC}\" kManufacturer_Name=\"${MANUFACTURER_ESC}\" kNumber_Of_Channels=${NUM_CHANNELS} kSampleRates=${SAMPLE_RATES_COMPACT} kDevice_IsHidden=false kDevice_HasInput=true kDevice_HasOutput=true
EOF

echo "==> Building ${DRIVER_NAME}.driver (Release, ${ARCH})..."
xcodebuild \
  -project "${SCRIPT_DIR}/${DRIVER_NAME}.xcodeproj" \
  -scheme "${DRIVER_NAME}" \
  -configuration Release \
  -arch "${ARCH}" \
  -derivedDataPath "${DERIVED_DATA}" \
  -xcconfig "${XCCONFIG_PATH}" \
  CONFIGURATION_BUILD_DIR="${PRODUCTS_DIR}" \
  CODE_SIGN_IDENTITY="" \
  CODE_SIGNING_REQUIRED=NO \
  CODE_SIGNING_ALLOWED=NO \
  build

if [[ ! -d "${BUNDLE_PATH}" ]]; then
  echo "Expected built bundle not found at ${BUNDLE_PATH}" >&2
  exit 1
fi

echo "==> Ad-hoc signing ${BUNDLE_PATH}..."
codesign --force --deep --sign - "${BUNDLE_PATH}"

echo "==> Verifying signature..."
codesign --verify --deep --strict --verbose=2 "${BUNDLE_PATH}"

if [[ "${BUILD_ONLY}" == true ]]; then
  echo "==> Build-only complete: ${BUNDLE_PATH}"
  exit 0
fi

echo "==> Installing to ${INSTALL_PATH} (requires sudo)..."
sudo rm -rf "${INSTALL_PATH}"
sudo cp -R "${BUNDLE_PATH}" "${INSTALL_PATH}"
sudo chown -R root:wheel "${INSTALL_PATH}"

echo "==> Restarting coreaudiod..."
sudo killall -9 coreaudiod || true

echo "==> Installed ${DEVICE_NAME} (${INSTALL_PATH})."
echo "    Verify with: system_profiler SPAudioDataType | grep -A 8 '${DEVICE_NAME}'"
