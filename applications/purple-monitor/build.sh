#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
SDK_LD="${ROOT}/../PurpleOS-Aegis_64/sdk/aegis-sdk/build/common/purple_gui.ld"
export RUSTFLAGS="-C relocation-model=static -C code-model=large -C target-feature=-avx,-avx2 -C link-arg=-T${SDK_LD} -C link-arg=-nostdlib -C link-arg=-static -C link-arg=-z -C link-arg=max-page-size=4096"
cargo build --manifest-path "${ROOT}/Cargo.toml" --release --target x86_64-unknown-none -p purple-monitor
mkdir -p "$(dirname "$0")/build"
cp "${ROOT}/target/x86_64-unknown-none/release/purple-monitor" "$(dirname "$0")/build/purple-monitor.elf"
echo "Built $(dirname "$0")/build/purple-monitor.elf"
