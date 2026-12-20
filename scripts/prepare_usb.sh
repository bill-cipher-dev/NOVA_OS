#!/usr/bin/env bash
set -euo pipefail

PROJECT_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ISO_PATH="$PROJECT_ROOT/build/NOVA_OS.iso"
USB_IMG="$PROJECT_ROOT/build/NOVA_USB.img"

if [[ ! -f "$ISO_PATH" ]]; then
    echo "Missing $ISO_PATH — run bash scripts/build_iso.sh first."
    exit 1
fi

if [[ "${1:-}" == "--device" ]]; then
    DEV="${2:-}"
    CONFIRM="${3:-}"
    if [[ -z "$DEV" || "$CONFIRM" != "--confirm-wipe" ]]; then
        echo "Refusing unsafe write. Usage:"
        echo "  $0 --device /dev/sdX --confirm-wipe"
        echo "Check removable USB devices first with: lsblk -o NAME,SIZE,TRAN,RM,MOUNTPOINT"
        exit 2
    fi
    if [[ ! -b "$DEV" ]]; then
        echo "Error: $DEV is not a block device."
        exit 2
    fi
    RM_FLAG="$(lsblk -no RM "$DEV" 2>/dev/null | head -n1 | tr -d ' ')"
    TRAN_FLAG="$(lsblk -no TRAN "$DEV" 2>/dev/null | head -n1 | tr -d ' ')"
    MOUNT_FLAG="$(lsblk -no MOUNTPOINT "$DEV" 2>/dev/null | grep -E '.+' || true)"
    if [[ "$RM_FLAG" != "1" && "$TRAN_FLAG" != "usb" ]]; then
        echo "SAFETY BLOCK: $DEV is NOT marked removable USB (RM=$RM_FLAG TRAN=$TRAN_FLAG)."
        echo "Aborting to protect host internal disk."
        exit 3
    fi
    if [[ -n "$MOUNT_FLAG" ]]; then
        echo "SAFETY BLOCK: $DEV has active mountpoints:"
        echo "$MOUNT_FLAG"
        echo "Unmount partitions first before flashing."
        exit 3
    fi
    echo "[USB] Flashing hybrid NOVA_OS.iso to $DEV..."
    sudo dd if="$ISO_PATH" of="$DEV" bs=4M status=progress oflag=sync
    sync
    echo "[USB] Done. Reboot laptop from $DEV (Legacy BIOS or UEFI without Secure Boot)."
    exit 0
fi

# Safe default mode: create/verify standalone raw USB image inside build/
cp "$ISO_PATH" "$USB_IMG"
ISO_BYTES="$(stat -c%s "$USB_IMG")"
PAD_BYTES=$((64 * 1024 * 1024))
if [[ "$ISO_BYTES" -lt "$PAD_BYTES" ]]; then
    truncate -s "$PAD_BYTES" "$USB_IMG"
fi

echo "[USB] Prepared safe test image: $USB_IMG (64MB hybrid BIOS+UEFI)"
xorriso -indev "$USB_IMG" -toc 2>/dev/null | grep -E "Boot record|Media summary|El Torito" || true
echo ""
echo "To test in QEMU UEFI:  qemu-system-x86_64 -bios /usr/share/ovmf/OVMF.fd -drive file=$USB_IMG,format=raw,if=ide -m 512M"
echo "To flash real USB:     bash scripts/prepare_usb.sh --device /dev/sdX --confirm-wipe"
