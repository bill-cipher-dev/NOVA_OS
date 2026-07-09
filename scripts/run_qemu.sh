#!/usr/bin/env bash
# NOVA_OS - scripts/run_qemu.sh
# تشغيل NOVA_OS.iso على QEMU (الآن qemu-system-x86_64 لأن النواة أصبحت 64-بت)
# مع توجيه منفذ Serial (COM1) إلى الطرفية الحالية.

set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f build/NOVA_OS.iso ]; then
    echo "لم يتم العثور على build/NOVA_OS.iso -- شغّل scripts/build_iso.sh أولاً."
    exit 1
fi

qemu-system-x86_64 \
    -cdrom build/NOVA_OS.iso \
    -serial stdio \
    -m 128M \
    -no-reboot \
    -no-shutdown
