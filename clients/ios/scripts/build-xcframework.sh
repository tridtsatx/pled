#!/usr/bin/env bash
set -euo pipefail

# Build pled-harness-remote-ffi for iOS device & Apple Silicon simulator,
# regenerate UniFFI Swift bindings, and package PledRCFFI.xcframework.
#
# Requirements (macOS):
#   - Xcode + Command Line Tools (xcodebuild)
#   - Rust toolchain with targets:
#       rustup target add aarch64-apple-ios aarch64-apple-ios-sim
#   - Optional: x86_64-apple-ios for Intel Mac simulators (set INCLUDE_X86_64_SIM=1)

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${IOS_DIR}/../.." && pwd)"

CRATE_NAME="pled-harness-remote-ffi"
LIB_NAME="libpled_harness_remote_ffi.a"
GENERATED_DIR="${IOS_DIR}/PledRC/Generated"
XCFRAMEWORK_OUT="${IOS_DIR}/PledRCFFI.xcframework"
TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/pled-rc-ios.XXXXXX")"

cleanup() {
    rm -rf "${STAGE_DIR}"
}
trap cleanup EXIT

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "error: build-xcframework.sh must be run on macOS with Xcode installed." >&2
    exit 1
fi

for cmd in cargo rustup xcodebuild; do
    if ! command -v "${cmd}" >/dev/null 2>&1; then
        echo "error: required command '${cmd}' not found in PATH." >&2
        exit 1
    fi
done

IOS_DEVICE_TARGET="aarch64-apple-ios"
IOS_SIM_ARM64_TARGET="aarch64-apple-ios-sim"
IOS_SIM_X86_TARGET="x86_64-apple-ios"

echo "==> Building ${CRATE_NAME} for ${IOS_DEVICE_TARGET} (release)..."
cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" \
    --release \
    --package "${CRATE_NAME}" \
    --lib \
    --target "${IOS_DEVICE_TARGET}"

echo "==> Building ${CRATE_NAME} for ${IOS_SIM_ARM64_TARGET} (release)..."
cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" \
    --release \
    --package "${CRATE_NAME}" \
    --lib \
    --target "${IOS_SIM_ARM64_TARGET}"

SIM_LIB_PATH="${TARGET_DIR}/${IOS_SIM_ARM64_TARGET}/release/${LIB_NAME}"
if [[ "${INCLUDE_X86_64_SIM:-0}" == "1" ]]; then
    echo "==> Building ${CRATE_NAME} for ${IOS_SIM_X86_TARGET} (release)..."
    cargo build --manifest-path "${REPO_ROOT}/Cargo.toml" \
        --release \
        --package "${CRATE_NAME}" \
        --lib \
        --target "${IOS_SIM_X86_TARGET}"

    SIM_LIB_PATH="${STAGE_DIR}/${LIB_NAME}"
    echo "==> Creating universal simulator staticlib with lipo..."
    lipo -create \
        "${TARGET_DIR}/${IOS_SIM_ARM64_TARGET}/release/${LIB_NAME}" \
        "${TARGET_DIR}/${IOS_SIM_X86_TARGET}/release/${LIB_NAME}" \
        -output "${SIM_LIB_PATH}"
fi

echo "==> Regenerating UniFFI Swift bindings into ${GENERATED_DIR}..."
mkdir -p "${GENERATED_DIR}"
cargo run --manifest-path "${REPO_ROOT}/Cargo.toml" \
    --package "${CRATE_NAME}" \
    --bin uniffi-bindgen \
    -- generate \
    --library "${TARGET_DIR}/${IOS_DEVICE_TARGET}/release/${LIB_NAME}" \
    --language swift \
    --out-dir "${GENERATED_DIR}"

HEADER_SRC="${GENERATED_DIR}/pled_harness_remote_ffiFFI.h"
MODULEMAP_SRC="${GENERATED_DIR}/pled_harness_remote_ffiFFI.modulemap"

if [[ ! -f "${HEADER_SRC}" || ! -f "${MODULEMAP_SRC}" ]]; then
    echo "error: expected generated header and modulemap in ${GENERATED_DIR}." >&2
    exit 1
fi

echo "==> Staging headers and module.modulemap..."
DEVICE_HEADERS="${STAGE_DIR}/device-headers"
SIM_HEADERS="${STAGE_DIR}/sim-headers"
mkdir -p "${DEVICE_HEADERS}" "${SIM_HEADERS}"

cp "${HEADER_SRC}" "${DEVICE_HEADERS}/pled_harness_remote_ffiFFI.h"
cp "${MODULEMAP_SRC}" "${DEVICE_HEADERS}/module.modulemap"
cp "${HEADER_SRC}" "${SIM_HEADERS}/pled_harness_remote_ffiFFI.h"
cp "${MODULEMAP_SRC}" "${SIM_HEADERS}/module.modulemap"

echo "==> Assembling ${XCFRAMEWORK_OUT}..."
rm -rf "${XCFRAMEWORK_OUT}"
xcodebuild -create-xcframework \
    -library "${TARGET_DIR}/${IOS_DEVICE_TARGET}/release/${LIB_NAME}" \
    -headers "${DEVICE_HEADERS}" \
    -library "${SIM_LIB_PATH}" \
    -headers "${SIM_HEADERS}" \
    -output "${XCFRAMEWORK_OUT}"

echo "==> Done: ${XCFRAMEWORK_OUT}"
