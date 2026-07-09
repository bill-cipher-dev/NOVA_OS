#!/usr/bin/env bash
# NOVA_OS - scripts/build_iso.sh
# يبني النواة (الآن x86_64 حقيقي، Phase 2) عبر cargo ثم يغلفها في صورة ISO
# قابلة للإقلاع عبر GRUB (Multiboot2).
#
# المتطلبات على جهازك:
#   - rustup + Rust nightly:      rustup toolchain install nightly
#   - rust-src component:         rustup component add rust-src --toolchain nightly
#   - nasm:                       apt install nasm
#   - grub-mkrescue + xorriso:    apt install grub-pc-bin xorriso mtools
#   - qemu-system-x86_64:         apt install qemu-system-x86

set -euo pipefail
cd "$(dirname "$0")/../core"

echo "[1/3] بناء النواة (cargo +nightly build, target x86_64)..."
cargo +nightly build --target x86_64-nova.json \
    -Zbuild-std=core,compiler_builtins \
    -Zbuild-std-features=compiler-builtins-mem \
    -Zjson-target-spec

KERNEL_ELF="target/x86_64-nova/debug/nova_kernel"

echo "[2/3] تجهيز شجرة صورة الإقلاع..."
ISO_DIR="../build/isodir"
rm -rf "$ISO_DIR"
mkdir -p "$ISO_DIR/boot/grub"
cp "$KERNEL_ELF" "$ISO_DIR/boot/nova_kernel"
cp "../boot/grub.cfg" "$ISO_DIR/boot/grub/grub.cfg"

echo "[3/3] بناء صورة NOVA_OS.iso عبر grub-mkrescue..."
grub-mkrescue -o "../build/NOVA_OS.iso" "$ISO_DIR"

echo "تم البناء بنجاح: build/NOVA_OS.iso"
