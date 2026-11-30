#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

dir_a=${1:?Expected first build directory}
dir_b=${2:?Expected second build directory}

status=0

for flavor in arm64 armv7; do
    shopt -s nullglob
    apks_a=("$dir_a/app/build/outputs/apk/$flavor/release/"*.apk)
    apks_b=("$dir_b/app/build/outputs/apk/$flavor/release/"*.apk)
    shopt -u nullglob

    if [[ ${#apks_a[@]} -ne 1 || ${#apks_b[@]} -ne 1 ]]; then
        echo "$flavor: expected 1 release APK in each build (found ${#apks_a[@]} and ${#apks_b[@]})" >&2
        status=1
        continue
    fi

    apk_a=${apks_a[0]}
    apk_b=${apks_b[0]}
    name_a=$(basename "$apk_a")
    name_b=$(basename "$apk_b")

    if [[ "$name_a" != "$name_b" ]]; then
        echo "$flavor: APK filename mismatch: $name_a vs $name_b" >&2
        status=1
        continue
    fi

    hash_a=$(sha256sum "$apk_a" | awk '{print $1}')
    hash_b=$(sha256sum "$apk_b" | awk '{print $1}')

    echo "$flavor ($name_a):"
    echo "  build A: $hash_a"
    echo "  build B: $hash_b"

    if [[ "$hash_a" != "$hash_b" ]]; then
        echo "::error::$flavor release APK ($name_a) is NOT reproducible"
        diff -u <(unzip -v "$apk_a") <(unzip -v "$apk_b") || true
        status=1
    else
        echo "  MATCH"
    fi
done

exit "$status"
