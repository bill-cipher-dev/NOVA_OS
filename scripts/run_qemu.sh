#!/usr/bin/env bash
set -euo pipefail

PROJECT_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ISO_PATH="$PROJECT_ROOT/build/NOVA_OS.iso"
DISK_PATH="$PROJECT_ROOT/build/nova_disk.img"

if [[ ! -f "$ISO_PATH" ]]; then
    echo "Missing $ISO_PATH — run bash scripts/build_iso.sh first."
    exit 1
fi

if [[ ! -f "$DISK_PATH" ]]; then
    qemu-img create -f raw "$DISK_PATH" 16M
fi

KVM_ARGS=()
if [[ -r /dev/kvm && -w /dev/kvm ]]; then
    KVM_ARGS=(-enable-kvm -cpu host)
    echo "[QEMU] KVM acceleration: ENABLED (-enable-kvm -cpu host)"
else
    KVM_ARGS=(-cpu qemu64)
    echo "[QEMU] KVM acceleration: UNAVAILABLE (using TCG)"
fi

AUDIO_ARGS=(-audiodev none,id=snd0 -device AC97,audiodev=snd0)
if [[ "${1:-}" == "--headless" ]]; then
    AUDIO_ARGS=(-audiodev "wav,id=snd0,path=/tmp/nova_qemu_audio.wav" -device AC97,audiodev=snd0)
    DISPLAY_ARGS=(-display none -monitor stdio -no-reboot -no-shutdown)
else
    if command -v pactl >/dev/null 2>&1 && pactl info >/dev/null 2>&1; then
        AUDIO_ARGS=(-audiodev pa,id=snd0 -device AC97,audiodev=snd0)
    elif command -v pw-cli >/dev/null 2>&1 && [[ -n "${XDG_RUNTIME_DIR:-}" && -S "${XDG_RUNTIME_DIR}/pipewire-0" ]]; then
        AUDIO_ARGS=(-audiodev pipewire,id=snd0 -device AC97,audiodev=snd0)
    elif [[ -e /dev/snd ]]; then
        AUDIO_ARGS=(-audiodev alsa,id=snd0 -device AC97,audiodev=snd0)
    fi
    DISPLAY_ARGS=(-display gtk,zoom-to-fit=on -serial stdio)
fi

exec qemu-system-x86_64 \
    "${KVM_ARGS[@]}" \
    -cdrom "$ISO_PATH" \
    -drive "file=$DISK_PATH,format=raw,if=ide,index=0,media=disk" \
    -smp 2 \
    -vga std \
    "${AUDIO_ARGS[@]}" \
    -netdev user,id=u1 \
    -device e1000,netdev=u1 \
    -m 512M \
    "${DISPLAY_ARGS[@]}"
