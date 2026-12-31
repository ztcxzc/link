#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# Builds bench.apk without Gradle. Usage: build.sh <output-dir>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"; out="$1"; mkdir -p "$out/classes"
sdk="${ANDROID_HOME:-$LOCALAPPDATA/Android/Sdk}"; bt="$sdk/build-tools/36.1.0"; jar="$sdk/platforms/android-34/android.jar"
export JAVA_HOME="${JAVA_HOME:-/c/Program Files/Android/Android Studio/jbr}"; export PATH="$JAVA_HOME/bin:$PATH"
w() { cygpath -m "$1"; }
"$bt/aapt2.exe" link -o "$(w "$out/base.apk")" -I "$(w "$jar")" --manifest "$(w "$here/AndroidManifest.xml")"
javac -nowarn -source 11 -target 11 -classpath "$(w "$jar")" -d "$(w "$out/classes")" "$(w "$here/src/dev/lanremote/bench/Bench.java")" 2>&1 | grep -v '^warning\|^Note\|^[0-9]* warning' || true
java -cp "$(w "$bt/lib/d8.jar")" com.android.tools.r8.D8 --release --min-api 31 --lib "$(w "$jar")" --output "$(w "$out")" $(find "$out/classes" -name '*.class' -exec cygpath -m {} \;)
(cd "$out" && jar uf base.apk classes.dex)
"$bt/zipalign.exe" -f 4 "$(w "$out/base.apk")" "$(w "$out/aligned.apk")"
java -jar "$(w "$bt/lib/apksigner.jar")" sign --ks "$(w "$HOME/.android/debug.keystore")" --ks-pass pass:android --out "$(w "$out/bench.apk")" "$(w "$out/aligned.apk")"
ls -l "$out/bench.apk"
