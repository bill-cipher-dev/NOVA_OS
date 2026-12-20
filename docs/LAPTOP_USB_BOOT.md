# NOVA_OS Real Laptop & USB Boot Guide

## Quick Safe Workflow
1. Build, sign, and verify the hybrid ISO:
   ```bash
   bash scripts/build_iso.sh && python3 scripts/sign_binary.py && python3 scripts/integrity_verify.py
   ```
2. Prepare and inspect a safe local USB disk image (`build/NOVA_USB.img`):
   ```bash
   bash scripts/prepare_usb.sh
   ```
3. To flash onto a **secondary removable USB drive only** (never your internal host disk):
   - Identify the USB device with `lsblk -o NAME,SIZE,TRAN,RM,MOUNTPOINT`.
   - Disable **Secure Boot** in laptop UEFI setup (BSOT signs NOVA_OS with the project's local RSA key `NOVASIG1`, not Microsoft UEFI CA).
   - Flash safely (script blocks non-removable or mounted disks):
     ```bash
     bash scripts/prepare_usb.sh --device /dev/sdX --confirm-wipe
     ```

## Hardware Readiness Matrix (Honest Status)
| Component | Status Today | Notes for Real Laptop Testing |
|---|---|---|
| Bootloader (`GRUB2`) | Hybrid Legacy BIOS verified; Pure UEFI Limited | `i386-pc` (Legacy/CSM) boots completely. Under pure `OVMF UEFI`, `grub.cfg` (`efi_gop`) loads without module errors, but fixed `1M` (`0x100000`) non-relocatable Multiboot2 link in `boot/linker.ld` + 32-bit `entry.asm` handoff requires **Legacy BIOS / CSM** enabled on laptops (Disable Secure Boot). |
| CPU / Memory Map | Dynamic Multiboot2 + SMP APIC | Reads real E820/UEFI RAM map; requires 64-bit x86_64 |
| Display | VBE / UEFI GOP Linear Framebuffer | 32bpp LFB works cleanly (`800x600`, `1024x768`, `1280x720`, or scaled) |
| Keyboard / Touchpad | `i8042` PS/2 (`IRQ 1` / `IRQ 12`) | Built-in laptop keyboards usually emulate PS/2; external **USB HID (`xHCI`) is NOT yet implemented** |
| Disk Storage | `ATA PIO` (`nova_disk.img` / IDE) | **AHCI/SATA & NVMe drivers are NOT yet implemented** — laptop boots into RAMFS (`NOVA_OS.iso` modules) |
| Network / Sound / Power | `e1000` (ON_DEMAND), `AC97`, `ACPI/CMOS` | Laptop Wi-Fi/Realtek NICs and HDA audio codecs require dedicated PCI drivers (reported honestly as `NO_HW`) |
| Web / Browser (`FIREFOX LITE`) | Plaintext `HTTP:80` text + Local Sim | **HTTPS/TLS 1.3, Gecko, and video decoding are NOT implemented** |
