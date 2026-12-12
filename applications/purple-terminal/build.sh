#!/usr/bin/env bash
# Build Purple Terminal (.apapplication v2 / GUI ABI v1) from the monorepo.
# The kernel tree had no build.sh for Terminal (it used a crate-local
# .cargo/config.toml); this script follows the Purple Files pattern.
# Bundle field values are taken from app.toml, verified against the shipped
# terminal.apapplication in the kernel repository.
# See applications/purple-files/build.sh for the packaging contract.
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

cargo build --manifest-path "$ROOT/Cargo.toml" -p purple-terminal --release --target x86_64-unknown-none

ELF="$ROOT/target/x86_64-unknown-none/release/terminal"
cp "$ELF" "$OUT_DIR/terminal.elf"
echo "Built static ELF: $OUT_DIR/terminal.elf"

if [[ -n "$PACKER" && -f "$PACKER" && -f "$PUBLISHER_KEY" && -n "$FONT" && -f "$FONT" ]]; then
    python3 "$PACKER" pack \
        "$OUT_DIR/terminal.elf" \
        "$OUT_DIR/terminal.apapplication" \
        --id terminal \
        --name "Purple Terminal" \
        --version 0.9.16 \
        --author "Purple OS" \
        --description "Native terminal using the AegisShell GUI command interface and the signed command database" \
        --priority 2 \
        --shell \
        --width 780 \
        --height 500 \
        --stack 262144 \
        --resources "$FONT" \
        --key "$PUBLISHER_KEY"
else
    echo "Skipping .apapplication packaging (set PURPLE_OS_ROOT, PUBLISHER_KEY, FONT to package)."
fi
