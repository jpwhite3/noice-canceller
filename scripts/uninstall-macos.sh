#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
BRANDING_RS="${REPO_ROOT}/crates/audio-engine/src/branding.rs"
DRIVER_ENV="${REPO_ROOT}/driver-macos/config.env"

extract_rust_const() {
  local name="$1"
  sed -n "s/^pub const ${name}: &str = \"\\([^\"]*\\)\";/\1/p" "${BRANDING_RS}" | head -n 1
}

APP_NAME="$(extract_rust_const APP_NAME)"
APP_BUNDLE_ID="$(extract_rust_const APP_BUNDLE_ID)"
CONFIG_DIR_NAME="$(extract_rust_const CONFIG_DIR_NAME)"
# shellcheck source=/dev/null
source "${DRIVER_ENV}"

REMOVE_PROFILES=false
for arg in "$@"; do
  case "${arg}" in
    --remove-profiles)
      REMOVE_PROFILES=true
      ;;
    -h|--help)
      echo "Usage: $0 [--remove-profiles]"
      echo "Removes /Applications/${APP_NAME}.app and /Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver."
      echo "Pass --remove-profiles to also delete saved per-microphone profiles."
      exit 0
      ;;
    *)
      echo "Unknown argument: ${arg}" >&2
      exit 1
      ;;
  esac
done

APP_PATH="/Applications/${APP_NAME}.app"
DRIVER_PATH="/Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver"
PROFILES_DIR="${HOME}/Library/Application Support/${CONFIG_DIR_NAME}"

if pgrep -x "${APP_NAME}" >/dev/null 2>&1; then
  echo "==> Stopping running ${APP_NAME}..."
  pkill -x "${APP_NAME}" || true
  sleep 1
fi

if [[ -d "${APP_PATH}" ]]; then
  echo "==> Removing ${APP_PATH}..."
  if [[ -w "/Applications" ]]; then
    rm -rf "${APP_PATH}"
  else
    sudo rm -rf "${APP_PATH}"
  fi
else
  echo "==> ${APP_PATH} not found; skipping."
fi

if [[ -d "${DRIVER_PATH}" ]]; then
  echo "==> Removing ${DRIVER_PATH} (requires sudo)..."
  sudo rm -rf "${DRIVER_PATH}"
  echo "==> Restarting coreaudiod..."
  sudo killall -9 coreaudiod || true
else
  echo "==> ${DRIVER_PATH} not found; skipping."
fi

if command -v pkgutil >/dev/null 2>&1; then
  for pkg_id in "${APP_BUNDLE_ID}" "${PLUGIN_BUNDLE_ID}"; do
    if pkgutil --pkgs 2>/dev/null | grep -qx "${pkg_id}"; then
      echo "==> Forgetting installer receipt ${pkg_id}..."
      sudo pkgutil --forget "${pkg_id}" >/dev/null || true
    fi
  done
fi

if [[ "${REMOVE_PROFILES}" == true && -d "${PROFILES_DIR}" ]]; then
  echo "==> Removing saved profiles at ${PROFILES_DIR}..."
  rm -rf "${PROFILES_DIR}"
fi

echo "==> ${APP_NAME} uninstalled."
