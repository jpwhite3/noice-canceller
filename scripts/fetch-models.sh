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

mkdir -p "${MODELS_DIR}"

for model in "${MODELS[@]}"; do
  dest="${MODELS_DIR}/${model}"
  if [[ -f "${dest}" && -s "${dest}" ]]; then
    echo "Already present: ${dest}"
    continue
  fi
  url="${BASE_URL}/${model}"
  echo "Downloading ${model}..."
  tmp="${dest}.part"
  curl -fL --retry 3 --retry-delay 2 -o "${tmp}" "${url}"
  mv "${tmp}" "${dest}"
  echo "Saved: ${dest}"
done

echo "Done. Models available in ${MODELS_DIR}:"
ls -lh "${MODELS_DIR}"/*.tar.gz
