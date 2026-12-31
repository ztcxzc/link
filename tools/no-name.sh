#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only
# Fails when a file contains the home folder of the person who built it: tools/no-name.sh FILE
u=$(basename "$HOME")
[ -s "$1" ] || { echo "$1 is missing"; exit 1; }
found=0; LC_ALL=C tr -d '\000' < "$1" | LC_ALL=C grep -qaE "(Users|home)[\\/]+$u" || found=$?
case $found in
    1) ;;
    0) echo "$1 contains your user name"; exit 1 ;;
    *) echo "$1 could not be checked"; exit 1 ;;
esac
