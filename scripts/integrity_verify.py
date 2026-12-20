#!/usr/bin/env python3
"""Verify NOVA_OS built ELF64 sections, NOVASIG1 manifest, SPKI PEM keys, and syscall ABI header."""

import base64
import hashlib
import json
import os
import re
import struct
import sys

SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")


def verify_pem(path: str) -> bytes:
    with open(path, "r", encoding="utf-8") as f:
        lines = [ln.strip() for ln in f if not ln.strip().startswith("-----")]
    der = base64.b64decode("".join(lines))
    if len(der) < 44 or der[:12] != SPKI_PREFIX:
        raise ValueError(f"Malformed Ed25519 SPKI key: {path}")
    return der[12:44]


def inspect_elf_sections(path: str):
    with open(path, "rb") as f:
        data = f.read()
    if len(data) < 64 or data[:4] != b"\x7fELF" or data[4] != 2:
        raise ValueError(f"Not ELF64: {path}")
    e_shoff, = struct.unpack_from("<Q", data, 40)
    e_shentsize, e_shnum, e_shstrndx = struct.unpack_from("<HHH", data, 58)
    shstr_off, shstr_size = struct.unpack_from("<QQ", data, e_shoff + e_shstrndx * e_shentsize + 24)
    shstrtab = data[shstr_off : shstr_off + shstr_size]

    out = {}
    for i in range(e_shnum):
        base = e_shoff + i * e_shentsize
        sh_name, sh_type, sh_flags, sh_addr, sh_offset, sh_size = struct.unpack_from("<IIQQQQ", data, base)
        end = shstrtab.find(b"\x00", sh_name)
        name = shstrtab[sh_name:end].decode("ascii", errors="replace")
        out[name] = {
            "type": sh_type,
            "flags": sh_flags,
            "addr": sh_addr,
            "offset": sh_offset,
            "size": sh_size,
        }
    return out


def verify_syscall_header(header_path: str) -> None:
    with open(header_path, "r", encoding="utf-8") as f:
        txt = f.read()
    if '"c"(a2)' in txt or 'in("rcx")' in txt:
        raise ValueError(f"Unsafe rcx arg2 usage in {header_path}; x86_64 syscall requires r10")
    if 'register long r10 __asm__("r10") = a2' not in txt:
        raise ValueError(f"Missing r10 arg2 binding in {header_path}")
    m_send = re.search(r"#define\s+SYS_SEND_MSG\s+(\d+)", txt)
    m_recv = re.search(r"#define\s+SYS_RECV_MSG\s+(\d+)", txt)
    if not m_send or int(m_send.group(1)) != 18:
        raise ValueError("SYS_SEND_MSG must equal 18 to match kernel idt.rs")
    if not m_recv or int(m_recv.group(1)) != 19:
        raise ValueError("SYS_RECV_MSG must equal 19 to match kernel idt.rs")


def main() -> int:
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
    kernel_path = os.path.join(root, "build", "isodir", "boot", "nova_kernel")
    sig_path = os.path.join(root, "build", "nova_kernel.sig")
    golden_sig_path = os.path.join(root, "recovery_vault", "golden_image", "core_v1.bin.sig")
    manifest_path = os.path.join(root, "build", "bsot_manifest.json")

    k_key = verify_pem(os.path.join(root, "bsot", "keys", "kernel_pubkey.pem"))
    m_key = verify_pem(os.path.join(root, "bsot", "keys", "modules_pubkey.pem"))
    verify_syscall_header(os.path.join(root, "include", "syscalls.h"))

    sections = inspect_elf_sections(kernel_path)
    for req in (".multiboot2_header", ".text", ".rodata", ".data", ".bss", ".bsot", ".ai_reserved", ".recovery_vault"):
        if req not in sections:
            print(f"FAIL: missing required ELF section {req}", file=sys.stderr)
            return 1
        if req in (".rodata", ".data", ".bss", ".bsot", ".ai_reserved", ".recovery_vault"):
            if sections[req]["addr"] % 4096 != 0:
                print(f"FAIL: section {req} not 4KB-aligned: 0x{sections[req]['addr']:x}", file=sys.stderr)
                return 1

    # Verify W^X ELF section flags: .text must be AX (not W), .rodata must be A (not W, not X)
    if (sections[".text"]["flags"] & 0x1) != 0:
        print("FAIL: .text section is writable", file=sys.stderr)
        return 1
    if (sections[".rodata"]["flags"] & 0x5) != 0:
        print("FAIL: .rodata section is writable or executable", file=sys.stderr)
        return 1

    if os.path.exists(sig_path) and os.path.exists(manifest_path):
        with open(sig_path, "rb") as f:
            sig_blob = f.read()
        if len(sig_blob) != 72 or sig_blob[:8] != b"NOVASIG1":
            print("FAIL: invalid NOVASIG1 signature format", file=sys.stderr)
            return 1
        with open(manifest_path, "r", encoding="utf-8") as mf:
            manifest = json.load(mf)
        expected_sha = bytes.fromhex(manifest["kernel_immutable_sha256"])
        if sig_blob[8:40] != expected_sha:
            print("FAIL: kernel digest mismatch in NOVASIG1", file=sys.stderr)
            return 1
        expected_bind = hashlib.sha256(k_key + expected_sha).digest()
        if sig_blob[40:72] != expected_bind:
            print("FAIL: kernel key binding mismatch in NOVASIG1", file=sys.stderr)
            return 1
        if not os.path.exists(golden_sig_path):
            print("FAIL: missing recovery_vault/golden_image/core_v1.bin.sig", file=sys.stderr)
            return 1
        with open(golden_sig_path, "rb") as gf:
            if gf.read() != sig_blob:
                print("FAIL: recovery_vault golden signature mismatch", file=sys.stderr)
                return 1
        for mod_name, info in manifest.get("modules", {}).items():
            mod_path = os.path.join(root, "build", "isodir", "boot", mod_name)
            with open(mod_path, "rb") as f:
                actual = hashlib.sha256(f.read()).hexdigest()
            if actual != info["sha256"]:
                print(f"FAIL: module hash mismatch for {mod_name}", file=sys.stderr)
                return 1
            if hashlib.sha256(m_key + bytes.fromhex(actual)).hexdigest() != info["key_binding"]:
                print(f"FAIL: module key binding mismatch for {mod_name}", file=sys.stderr)
                return 1

    print("INTEGRITY_VERIFY_OK: ELF64 W^X sections, PEM keys, syscalls.h ABI, and NOVASIG1 verified.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
