#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORKSPACE="$(cd "$SCRIPT_DIR/../.." && pwd)"
KERNEL_ROOT="${PURPLE_OS_ROOT:-$WORKSPACE/../PurpleOS-Aegis_64}"
LDSCRIPT="${LDSCRIPT:-$KERNEL_ROOT/sdk/aegis-sdk/build/common/purple_gui.ld}"

export RUSTFLAGS="-C relocation-model=static -C code-model=large -C target-feature=-avx,-avx2 -C link-arg=-T$LDSCRIPT -C link-arg=-nostdlib -C link-arg=-static -C link-arg=-z -C link-arg=max-page-size=4096"

cargo build --manifest-path "$WORKSPACE/Cargo.toml" -p purple-terminal --release --target x86_64-unknown-none

mkdir -p "$SCRIPT_DIR/build"
cp "$WORKSPACE/target/x86_64-unknown-none/release/purple-terminal" "$SCRIPT_DIR/build/purple-terminal.elf"
echo "[OK] Built Ring-3 ELF: $SCRIPT_DIR/build/purple-terminal.elf"
