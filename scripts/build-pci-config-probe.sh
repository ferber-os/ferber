#!/usr/bin/env bash
# Read-only root configuration access comparison, without device takeover.
set -euo pipefail
repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[[ $# -ge 1 && $# -le 2 ]] || { echo 'usage: build-pci-config-probe.sh qemu|msi [OUTPUT_ISO]' >&2; exit 2; }
profile=$1
case "$profile" in
    qemu) features=pci-config-probe,qemu-debug-port ;;
    msi) features=pci-config-probe ;;
    *) echo 'profile must be qemu or msi' >&2; exit 2 ;;
esac
output=$(realpath -m "${2:-"$repo_root/ferber-pci-config-$profile.iso"}")
build_root="$repo_root/target/pci-config-probe/$profile"
CARGO_TARGET_DIR="$build_root/kernel" bash "$repo_root/scripts/x86-preview.sh" --release --features "$features" >&2
(cd "$repo_root/boot/uefi" && CARGO_TARGET_DIR="$build_root/loader" \
    cargo +nightly build --release --target x86_64-unknown-uefi --features pci-config-probe) >&2
bash "$repo_root/scripts/build-iso.sh" \
    "$build_root/kernel/x86_64-unknown-none/release/ferber" \
    "$build_root/loader/x86_64-unknown-uefi/release/ferber-uefi-loader.efi" "$output" >&2
printf '%s\n' "$output"
