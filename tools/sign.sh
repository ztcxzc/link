#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# Signs the Windows installer of a release: tools/sign.sh VERSION FILE  ->  FILE.sig
# With "hash:<64 hex digits>" instead of a file it signs that hash and writes to the third argument.
# Uses the same key as the Android app; see documentation/building.md.
set -euo pipefail
dir="$HOME/.lan-remote"
export P=$(sed -n 's/^password=//p' "$dir/signing.properties" | tr -d '\r')
case $2 in hash:*) sha=${2#hash:} out=$3 ;; *) sha=$(sha256sum "$2" | cut -c1-64) out=$2.sig ;; esac
key=$(mktemp); trap 'rm -f "$key"' EXIT
openssl pkcs12 -in "$dir/release.p12" -nocerts -nodes -passin env:P 2>/dev/null > "$key"
printf 'LAN Remote %s\n%s\n' "$1" "$sha" | openssl dgst -sha256 -sign "$key" -out "$out"
