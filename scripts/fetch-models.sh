#!/usr/bin/env bash
set -euo pipefail

# Downloads official DeepFilterNet3 ONNX model tarballs into models/.
# Models are gitignored (models/*.tar.gz) and loaded at runtime by DeepFilterDenoiser.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
MODELS_DIR="${REPO_ROOT}/models"

DFN_REV="7b14b895fe7fc42cab72b4a4c1e49c982bd6404b"
BASE_URL="https://raw.githubusercontent.com/Rikorose/DeepFilterNet/${DFN_REV}/models"

MODELS=(
  "DeepFilterNet3_ll_onnx.tar.gz"
  "DeepFilterNet3_onnx.tar.gz"
)

expected_sha256() {
  case "$1" in
    DeepFilterNet3_ll_onnx.tar.gz)
      echo "5998e58e8ba0e09bb76986ef97b84afa065a571ef282d4a1222f341e3251cf3a"
      ;;
    DeepFilterNet3_onnx.tar.gz)
      echo "c94d91f70911001c946e0fabb4aa9adc37045f45a03b56008cb0c8244cb63616"
      ;;
    *)
      echo ""
      ;;
  esac
}

sha256_file() {
  local file="$1"
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "${file}" | awk '{print $1}'
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum "${file}" | awk '{print $1}'
  else
    echo "ERROR: neither shasum nor sha256sum is available for checksum verification" >&2
    exit 1
  fi
}

verify_checksum() {
  local file="$1"
  local model="$2"
  local expected actual
  expected="$(expected_sha256 "${model}")"
  if [[ -z "${expected}" ]]; then
    echo "ERROR: no expected SHA-256 digest configured for ${model}" >&2
    return 1
  fi
  actual="$(sha256_file "${file}")"
  if [[ "${actual}" != "${expected}" ]]; then
    echo "ERROR: SHA-256 mismatch for ${model}" >&2
    echo "  expected: ${expected}" >&2
    echo "  actual:   ${actual}" >&2
    return 1
  fi
}

mkdir -p "${MODELS_DIR}"

for model in "${MODELS[@]}"; do
  dest="${MODELS_DIR}/${model}"
  if [[ -f "${dest}" && -s "${dest}" ]]; then
    verify_checksum "${dest}" "${model}" || {
      echo "Existing file failed verification; remove ${dest} and re-run." >&2
      exit 1
    }
    echo "Already present (SHA-256 OK): ${dest}"
    continue
  fi
  url="${BASE_URL}/${model}"
  echo "Downloading ${model}..."
  tmp="${dest}.part"
  curl -fL --retry 3 --retry-delay 2 -o "${tmp}" "${url}"
  if ! verify_checksum "${tmp}" "${model}"; then
    rm -f "${tmp}"
    exit 1
  fi
  mv "${tmp}" "${dest}"
  echo "Saved (SHA-256 OK): ${dest}"
done

echo "Done. Models available in ${MODELS_DIR}:"
ls -lh "${MODELS_DIR}"/*.tar.gz
