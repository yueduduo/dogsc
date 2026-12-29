#!/usr/bin/env bash
set -euo pipefail
base="$(cd "$(dirname "$0")" && pwd)"
target="${CARGO_TARGET_DIR:-$base/target}"
if [[ -f "$HOME/.cargo/env" ]] && ! command -v cargo >/dev/null; then
    source "$HOME/.cargo/env"
fi
if command -v cargo >/dev/null; then
    cargo build --manifest-path "$base/Cargo.toml" --target-dir "$target" --release --locked --bins
fi
dogsc="$target/release/dogsc"
if [[ ! -x "$dogsc" ]]; then
    printf '请先安装 Rust 工具链，或安装 dist 下的 deb 包后运行 dogsc。\n' >&2
    exit 1
fi
exec "$dogsc" "$@"
