# SPDX-FileCopyrightText: 2026 ztcxzc
# SPDX-License-Identifier: GPL-3.0-only

# To be sourced. Compilers write the full path of each library into the program, and with it the user's name.
# NO_PATHS is the list of flags, for cargo's --config, that shortens them.
_cargo="${CARGO_HOME:-$HOME/.cargo}"; _here="$PWD"
if command -v cygpath >/dev/null; then _cargo=$(cygpath -w "$_cargo"); _here=$(cygpath -w "$_here"); fi
NO_PATHS="'--remap-path-prefix=$_cargo=cargo', '--remap-path-prefix=$_here=src'"
