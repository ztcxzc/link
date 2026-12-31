#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# Builds with the Gradle and JDK already on this PC, e.g. ./gradle.sh :app:assembleDebug
set -e
cd "$(dirname "$0")"
export JAVA_HOME="${JAVA_HOME_LANREMOTE:-/c/Program Files/Android/Android Studio/jbr}"
export ANDROID_HOME="${ANDROID_HOME:-$(cygpath -m "$LOCALAPPDATA")/Android/Sdk}"
exec "$(ls -d "$HOME"/.gradle/wrapper/dists/gradle-9.5.1-bin/*/gradle-9.5.1/bin/gradle | head -1)" "$@"
