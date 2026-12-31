#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# Builds the Rust library for every kind of Android device. Name some to build only those, e.g. ./build-native.sh arm64-v8a
set -euo pipefail
cd "$(dirname "$0")/.."
sdk="${ANDROID_HOME:-$LOCALAPPDATA/Android/Sdk}"
bin="$sdk/ndk/28.2.13676358/toolchains/llvm/prebuilt/windows-x86_64/bin"
api=28
. tools/paths.sh
for abi in "${@:-arm64-v8a armeabi-v7a x86_64}"; do for a in $abi; do
    case $a in
        arm64-v8a) target=aarch64-linux-android clang=aarch64-linux-android ;;
        armeabi-v7a) target=armv7-linux-androideabi clang=armv7a-linux-androideabi ;;
        x86_64) target=x86_64-linux-android clang=x86_64-linux-android ;;
    esac
    low=${target//-/_} up=$(echo "${target//-/_}" | tr a-z A-Z)
    export "CARGO_TARGET_${up}_LINKER=$bin/$clang$api-clang.cmd" "CC_$low=$bin/clang.exe" "AR_$low=$bin/llvm-ar.exe" "CFLAGS_$low=--target=$clang$api"
    cargo build --release -p lanremote-android --target $target \
        --config "target.$target.rustflags=['-Clink-arg=-Wl,-z,max-page-size=16384', $NO_PATHS]"
    out=android-client/app/src/main/jniLibs/$a
    mkdir -p "$out"
    cp target/$target/release/liblanremote.so "$out/"
done; done
