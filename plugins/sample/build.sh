#!/bin/sh
# Build the sample plugin as a macOS dynamic library.
#
#   plugins/sample/build.sh [output-dir]
#
# Output: <output-dir>/HelloPlugin.dylib (default output dir: plugins/sample/build).
# Builds a universal (arm64 + x86_64) binary when the toolchain supports it,
# otherwise a native one. Install it as
#   ~/Library/Application Support/Rusty Notepad/plugins/HelloPlugin/HelloPlugin.dylib
set -eu

HERE="$(cd "$(dirname "$0")" && pwd)"
INCLUDE="$HERE/../include"
OUT_DIR="${1:-$HERE/build}"
CC="${CC:-cc}"
OUT="$OUT_DIR/HelloPlugin.dylib"

mkdir -p "$OUT_DIR"

CFLAGS="-std=c11 -O2 -Wall -Wextra -fvisibility=hidden -I$INCLUDE"
LDFLAGS="-dynamiclib -install_name @rpath/HelloPlugin.dylib -mmacosx-version-min=11.0"

if "$CC" $CFLAGS $LDFLAGS -arch arm64 -arch x86_64 "$HERE/HelloPlugin.c" -o "$OUT" 2>/dev/null; then
    echo "built $OUT (universal: arm64 x86_64)"
else
    "$CC" $CFLAGS $LDFLAGS "$HERE/HelloPlugin.c" -o "$OUT"
    echo "built $OUT (native: $(uname -m))"
fi
