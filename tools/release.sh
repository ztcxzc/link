#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# Builds both apps for a release: tools/release.sh VERSION  ->  dist/ with the three files to publish.
set -euo pipefail
cd "$(dirname "$0")/.."
v=${1:?"Which version? For example: tools/release.sh 1.2.3"}
grep -q "^version = \"$v\"" Cargo.toml && grep -q "versionName = \"$v\"" android-client/app/build.gradle.kts || { echo "Cargo.toml and build.gradle.kts must both say $v"; exit 1; }
# Every copy has to come with the licenses of what is in it.
python tools/third-party.py --check
. tools/paths.sh
cargo build --release -p lan-remote --config "target.x86_64-pc-windows-msvc.rustflags=[$NO_PATHS]"
bash android-client/build-native.sh
bash android-client/gradle.sh -q :app:assembleRelease
mkdir -p dist
cp target/release/lan-remote.exe dist/LAN-Remote-Setup.exe
cp android-client/app/build/outputs/apk/release/app-release.apk dist/LAN-Remote.apk
# Nothing that is published may name the person who built it.
for f in dist/LAN-Remote-Setup.exe android-client/app/src/main/jniLibs/*/liblanremote.so; do bash tools/no-name.sh "$f"; done
bash tools/sign.sh "$v" dist/LAN-Remote-Setup.exe
ls -l dist
