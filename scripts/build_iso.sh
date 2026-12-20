#!/usr/bin/env bash
set -euo pipefail
PROJECT_ROOT="$(cd "$(dirname "$0")/.." && pwd)"

echo "[1/6] Building NOVA_OS microkernel (core/)..."
cd "$PROJECT_ROOT/core"
cargo +nightly build --target x86_64-nova.json \
    -Zbuild-std=core,alloc,compiler_builtins \
    -Zbuild-std-features=compiler-builtins-mem \
    -Zjson-target-spec

echo "[2/6] Building Rust Ring 3 userland services..."
for manifest in \
    "$PROJECT_ROOT/services/vfs/Cargo.toml" \
    "$PROJECT_ROOT/services/auth_server/Cargo.toml" \
    "$PROJECT_ROOT/services/net/Cargo.toml" \
    "$PROJECT_ROOT/services/input_server/Cargo.toml" \
    "$PROJECT_ROOT/services/sentinel/Cargo.toml" \
    "$PROJECT_ROOT/services/ai_services/Cargo.toml"
do
    cargo +nightly build --manifest-path "$manifest" \
        --target "$PROJECT_ROOT/core/x86_64-nova.json" \
        -Zbuild-std=core,compiler_builtins \
        -Zbuild-std-features=compiler-builtins-mem \
        -Zjson-target-spec
done

echo "[3/6] Building C Ring 3 AES-256 storage service (services/storage/)..."
mkdir -p "$PROJECT_ROOT/build/obj"
for csrc in encrypted_io.c vfs.c; do
    gcc -m64 -ffreestanding -fstack-protector-strong -mstack-protector-guard=global \
        -mno-red-zone -fno-pic -fno-pie -mcmodel=small -Wall -Wextra -Werror -O2 \
        -I"$PROJECT_ROOT/include" \
        -c "$PROJECT_ROOT/services/storage/$csrc" \
        -o "$PROJECT_ROOT/build/obj/storage_${csrc%.c}.o"
done
ld -nostdlib -static -no-pie -z separate-code -z noexecstack -z relro -z now -e _start \
    "$PROJECT_ROOT/build/obj/storage_encrypted_io.o" \
    "$PROJECT_ROOT/build/obj/storage_vfs.o" \
    -o "$PROJECT_ROOT/build/storage.elf"

echo "[4/6] Building C++ Ring 3 Secure GUI service (gui_secure/)..."
for cppsrc in \
    "gui_secure/core/compositor.cpp" \
    "gui_secure/core/renderer_vulkan.cpp" \
    "gui_secure/desktop/panel_secure.cpp" \
    "gui_secure/desktop/desktop_manager.cpp"
do
    base="$(basename "$cppsrc" .cpp)"
    g++ -m64 -std=c++17 -ffreestanding -fno-exceptions -fno-rtti -fno-threadsafe-statics \
        -fstack-protector-strong -mstack-protector-guard=global \
        -mno-red-zone -fno-pic -fno-pie -mcmodel=small -Wall -Wextra -Werror -O2 \
        -I"$PROJECT_ROOT/include" -I"$PROJECT_ROOT/gui_secure/include" \
        -c "$PROJECT_ROOT/$cppsrc" \
        -o "$PROJECT_ROOT/build/obj/gui_${base}.o"
done
ld -nostdlib -static -no-pie -z separate-code -z noexecstack -z relro -z now -e _start \
    "$PROJECT_ROOT/build/obj/gui_compositor.o" \
    "$PROJECT_ROOT/build/obj/gui_renderer_vulkan.o" \
    "$PROJECT_ROOT/build/obj/gui_panel_secure.o" \
    "$PROJECT_ROOT/build/obj/gui_desktop_manager.o" \
    -o "$PROJECT_ROOT/build/gui_secure.elf"

KERNEL_ELF="$PROJECT_ROOT/core/target/x86_64-nova/debug/nova_kernel"
VFS_ELF="$PROJECT_ROOT/services/vfs/target/x86_64-nova/debug/nova_vfs"
AUTH_ELF="$PROJECT_ROOT/services/auth_server/target/x86_64-nova/debug/nova_auth_server"
NET_ELF="$PROJECT_ROOT/services/net/target/x86_64-nova/debug/nova_net"
INPUT_ELF="$PROJECT_ROOT/services/input_server/target/x86_64-nova/debug/nova_input_server"
SENTINEL_ELF="$PROJECT_ROOT/services/sentinel/target/x86_64-nova/debug/nova_sentinel"
AI_SVC_ELF="$PROJECT_ROOT/services/ai_services/target/x86_64-nova/debug/nova_ai_services"
STORAGE_ELF="$PROJECT_ROOT/build/storage.elf"
GUI_ELF="$PROJECT_ROOT/build/gui_secure.elf"

echo "[5/6] Staging ISO boot tree and Multiboot2 modules..."
ISO_DIR="$PROJECT_ROOT/build/isodir"
rm -rf "$ISO_DIR"
mkdir -p "$ISO_DIR/boot/grub"
cp "$KERNEL_ELF"   "$ISO_DIR/boot/nova_kernel"
cp "$VFS_ELF"      "$ISO_DIR/boot/vfs.elf"
cp "$AUTH_ELF"     "$ISO_DIR/boot/auth.elf"
cp "$NET_ELF"      "$ISO_DIR/boot/net.elf"
cp "$INPUT_ELF"    "$ISO_DIR/boot/input.elf"
cp "$SENTINEL_ELF" "$ISO_DIR/boot/sentinel.elf"
cp "$STORAGE_ELF"  "$ISO_DIR/boot/storage.elf"
cp "$AI_SVC_ELF"   "$ISO_DIR/boot/ai_services.elf"
cp "$GUI_ELF"      "$ISO_DIR/boot/gui_secure.elf"
cp "$PROJECT_ROOT/boot/grub.cfg" "$ISO_DIR/boot/grub/grub.cfg"

echo "[6/6] Generating NOVA_OS.iso via grub-mkrescue..."
grub-mkrescue -o "$PROJECT_ROOT/build/NOVA_OS.iso" "$ISO_DIR"

echo "Build complete: build/NOVA_OS.iso"
