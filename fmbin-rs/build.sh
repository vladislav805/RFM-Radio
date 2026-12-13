#!/usr/bin/env bash

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
ASSETS_DIR="${ROOT_DIR}/app/src/main/assets"
REQUIRED_NDK_VERSION="29.0.14033849"
ANDROID_API_LEVEL="21"

export PATH="${HOME}/.cargo/bin:${PATH}"

resolve_toolchain() {
    local sdk_root="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-}}"

    if [[ -z "${sdk_root}" && -n "${ANDROID_NDK_HOME:-}" ]]; then
        sdk_root="$(cd "${ANDROID_NDK_HOME}/../.." && pwd)"
    fi

    if [[ -z "${sdk_root}" ]]; then
        echo "ANDROID_SDK_ROOT or ANDROID_HOME must point to the Android SDK" >&2
        exit 1
    fi

    export ANDROID_NDK_HOME="${sdk_root}/ndk/${REQUIRED_NDK_VERSION}"
    TOOLCHAIN_BIN="${ANDROID_NDK_HOME}/toolchains/llvm/prebuilt/linux-x86_64/bin"

    if [[ ! -d "${TOOLCHAIN_BIN}" ]]; then
        echo "Android NDK ${REQUIRED_NDK_VERSION} toolchain not found at ${TOOLCHAIN_BIN}" >&2
        exit 1
    fi

    if ! command -v cargo >/dev/null 2>&1; then
        echo "cargo not found in PATH" >&2
        exit 1
    fi
}

build_target() {
    local target="$1"
    local linker="$2"
    local dest_name="$3"

    local env_key
    env_key="$(echo "${target}" | tr '[:lower:]-' '[:upper:]_')"
    local cargo_home="${CARGO_HOME:-${HOME}/.cargo}"
    local rustflags="--remap-path-prefix=${ROOT_DIR}=/src --remap-path-prefix=${cargo_home}=/cargo --remap-path-prefix=${ANDROID_NDK_HOME}=/ndk -C link-arg=-Wl,--build-id=none"
    if [[ -n "${RUSTFLAGS:-}" ]]; then
        rustflags="${RUSTFLAGS} ${rustflags}"
    fi

    echo "Building Rust fmbin for ${target}..."
    (
        cd "${SCRIPT_DIR}"
        env \
            "CARGO_INCREMENTAL=0" \
            "RUSTFLAGS=${rustflags}" \
            "CARGO_TARGET_${env_key}_LINKER=${TOOLCHAIN_BIN}/${linker}" \
            "CC_${target//-/_}=${TOOLCHAIN_BIN}/${linker}" \
            "AR_${target//-/_}=${TOOLCHAIN_BIN}/llvm-ar" \
            cargo build \
                --locked \
                --manifest-path "${SCRIPT_DIR}/Cargo.toml" \
                --release \
                --target "${target}"
    )

    local built_bin="${SCRIPT_DIR}/target/${target}/release/fmbin"
    if [[ ! -f "${built_bin}" ]]; then
        echo "Built binary not found: ${built_bin}" >&2
        exit 1
    fi

    mkdir -p "${ASSETS_DIR}"
    cp -f "${built_bin}" "${ASSETS_DIR}/${dest_name}"
    echo "Copied ${built_bin} -> ${ASSETS_DIR}/${dest_name}"
}

main() {
    resolve_toolchain

    build_target \
        "armv7-linux-androideabi" \
        "armv7a-linux-androideabi${ANDROID_API_LEVEL}-clang" \
        "fmbin-armv7a"

    build_target \
        "aarch64-linux-android" \
        "aarch64-linux-android${ANDROID_API_LEVEL}-clang" \
        "fmbin-aarch64"
}

main "$@"
