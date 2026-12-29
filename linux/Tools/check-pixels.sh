#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
directory="$(mktemp -d)"
trap 'rm -r -- "$directory"' EXIT
cc="${CLANG:-clang}"
if [[ $cc == clang ]] && ! command -v clang >/dev/null; then cc=clang-10; fi
if [[ $cc == clang-10 && -d /usr/lib/llvm-10/lib ]]; then export LD_LIBRARY_PATH="/usr/lib/llvm-10/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"; fi
for source in BitPlanes MotionPixels; do
    "$cc" -O2 -I../Sources/MotionPixels/include -c "../Sources/MotionPixels/$source.c" -o "$directory/$source.o"
done
rustc --edition=2021 -O --test Tests/MotionPixelsTests/Parity.rs \
    -C "link-arg=$directory/BitPlanes.o" -C "link-arg=$directory/MotionPixels.o" -o "$directory/test"
"$directory/test"
