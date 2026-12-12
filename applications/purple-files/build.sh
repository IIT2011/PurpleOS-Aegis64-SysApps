#!/usr/bin/env bash
# Build Purple Files (.apapplication v2 / GUI ABI v1) from the monorepo.
# Packaging (ELF -> APEXEC -> signed bundle) uses the canonical packer from
# a PurpleOS-Aegis_64 checkout when PURPLE_OS_ROOT is set; the resulting
# bundle can then be validated with `cargo run -p ap-pack -- validate ...`.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
LDSCRIPT="${LDSCRIPT:-$ROOT/build/common/purple_gui.ld}"
PURPLE_OS_ROOT="${PURPLE_OS_ROOT:-}"
PACKER="${PACKER:-${PURPLE_OS_ROOT:+$PURPLE_OS_ROOT/scripts/package_gui_app.py}}"
PUBLISHER_KEY="${PUBLISHER_KEY:-publisher.pem}"
FONT="${FONT:-${PURPLE_OS_ROOT:+$PURPLE_OS_ROOT/assets/fonts/Inter/Inter-Regular.ttf}}"
OUT_DIR="${OUT_DIR:-$SCRIPT_DIR/out}"
mkdir -p "$OUT_DIR"

export RUSTFLAGS="-C relocation-model=static -C code-model=large -C target-feature=-avx,-avx2 -C link-arg=-T$LDSCRIPT -C link-arg=-nostdlib -C link-arg=-static -C link-arg=-z -C link-arg=max-page-size=4096"

cargo build --manifest-path "$ROOT/Cargo.toml" -p purple-files --release --target x86_64-unknown-none

ELF="$ROOT/target/x86_64-unknown-none/release/purple-files"
cp "$ELF" "$OUT_DIR/purple-files.elf"
echo "Built static ELF: $OUT_DIR/purple-files.elf"

if [[ -n "$PACKER" && -f "$PACKER" && -f "$PUBLISHER_KEY" && -n "$FONT" && -f "$FONT" ]]; then
    python3 "$PACKER" pack \
        "$OUT_DIR/purple-files.elf" \
        "$OUT_DIR/purple.files.apapplication" \
        --id purple.files \
        --name "Purple Files" \
        --version 1.0.0 \
        --author "Purple OS" \
        --description "Native file explorer with Live Aero glass" \
        --priority 2 \
        --shell \
        --width 800 \
        --height 520 \
        --stack 262144 \
        --resources "$FONT" \
        --key "$PUBLISHER_KEY"
else
    echo "Skipping .apapplication packaging (set PURPLE_OS_ROOT, PUBLISHER_KEY, FONT to package)."
fi
