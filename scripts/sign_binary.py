#!/usr/bin/env python3
"""Generate NOVASIG1 kernel signature trailer and bsot_manifest.json from built ELF64 artifacts."""

import base64
import hashlib
import json
import os
import struct
import sys

SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")


def parse_elf64_immutable(path: str):
    with open(path, "rb") as f:
        data = f.read()

    if len(data) < 64 or data[:4] != b"\x7fELF" or data[4] != 2:
        raise ValueError(f"{path} is not a valid ELF64 binary")

    e_shoff, = struct.unpack_from("<Q", data, 40)
    e_shentsize, e_shnum, e_shstrndx = struct.unpack_from("<HHH", data, 58)
    if e_shoff == 0 or e_shnum == 0:
        raise ValueError(f"{path} has no section headers")

    shstr_off, shstr_size = struct.unpack_from("<QQ", data, e_shoff + e_shstrndx * e_shentsize + 24)
    shstrtab = data[shstr_off : shstr_off + shstr_size]

    sections = {}
    for i in range(e_shnum):
        base = e_shoff + i * e_shentsize
        sh_name, sh_type, sh_flags, sh_addr, sh_offset, sh_size = struct.unpack_from(
            "<IIQQQQ", data, base
        )
        end = shstrtab.find(b"\x00", sh_name)
        name = shstrtab[sh_name:end].decode("ascii", errors="replace")
        sections[name] = {
            "type": sh_type,
            "flags": sh_flags,
            "addr": sh_addr,
            "offset": sh_offset,
            "size": sh_size,
            "bytes": data[sh_offset : sh_offset + sh_size] if sh_type != 8 else b"",
        }
    return data, sections


def decode_spki_pem(pem_path: str) -> bytes:
    with open(pem_path, "r", encoding="utf-8") as f:
        lines = [ln.strip() for ln in f if not ln.strip().startswith("-----")]
    der = base64.b64decode("".join(lines))
    if len(der) < 44 or der[:12] != SPKI_PREFIX:
        raise ValueError(f"Invalid Ed25519 SPKI PEM key: {pem_path}")
    return der[12:44]


def main() -> int:
    root = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
    kernel_path = os.path.join(root, "build", "isodir", "boot", "nova_kernel")
    if not os.path.exists(kernel_path):
        kernel_path = os.path.join(root, "core", "target", "x86_64-nova", "debug", "nova_kernel")
    if not os.path.exists(kernel_path):
        print(f"ERROR: kernel binary not found at {kernel_path}", file=sys.stderr)
        return 1

    kernel_key = decode_spki_pem(os.path.join(root, "bsot", "keys", "kernel_pubkey.pem"))
    modules_key = decode_spki_pem(os.path.join(root, "bsot", "keys", "modules_pubkey.pem"))

    _, sections = parse_elf64_immutable(kernel_path)
    if ".text" not in sections:
        print("ERROR: .text section missing in nova_kernel", file=sys.stderr)
        return 1

    text_sec = sections[".text"]
    ro_sec = sections.get(".rodata", {"addr": text_sec["addr"] + text_sec["size"], "size": 0, "bytes": b""})
    mb_sec = sections.get(".multiboot2_header", {"bytes": b""})

    # Match linker.ld immutable region [__text_start .. __rodata_end)
    imm_hash256 = hashlib.sha256()
    imm_hash512 = hashlib.sha512()

    text_span = (ro_sec["addr"] - text_sec["addr"]) if ".rodata" in sections else text_sec["size"]
    pad_between_mb_and_text = max(0, text_sec["addr"] - mb_sec.get("addr", text_sec["addr"]) - len(mb_sec["bytes"]))
    pad_between_text_and_ro = max(0, text_span - len(text_sec["bytes"]))

    chunks = [
        mb_sec["bytes"],
        b"\x00" * pad_between_mb_and_text,
        text_sec["bytes"],
        b"\x00" * pad_between_text_and_ro,
        ro_sec["bytes"],
    ]
    # Align rodata end up to 4096 as in linker.ld (__rodata_end)
    total_imm_bytes = sum(len(c) for c in chunks)
    ro_pad = (4096 - (total_imm_bytes % 4096)) % 4096
    chunks.append(b"\x00" * ro_pad)

    for c in chunks:
        if c:
            imm_hash256.update(c)
            imm_hash512.update(c)

    k_sha256 = imm_hash256.digest()
    k_sha512 = imm_hash512.digest()

    out_dir = os.path.join(root, "build")
    os.makedirs(out_dir, exist_ok=True)
    sig_path = os.path.join(out_dir, "nova_kernel.sig")
    golden_sig_dir = os.path.join(root, "recovery_vault", "golden_image")
    os.makedirs(golden_sig_dir, exist_ok=True)
    golden_sig_path = os.path.join(golden_sig_dir, "core_v1.bin.sig")

    binding = hashlib.sha256(kernel_key + k_sha256).digest()
    sig_bytes = b"NOVASIG1" + k_sha256 + binding
    with open(sig_path, "wb") as f:
        f.write(sig_bytes)
    with open(golden_sig_path, "wb") as gf:
        gf.write(sig_bytes)

    modules_info = {}
    boot_dir = os.path.join(root, "build", "isodir", "boot")
    if os.path.isdir(boot_dir):
        for fname in sorted(os.listdir(boot_dir)):
            if fname.endswith(".elf"):
                fpath = os.path.join(boot_dir, fname)
                with open(fpath, "rb") as mf:
                    mbytes = mf.read()
                m256 = hashlib.sha256(mbytes).hexdigest()
                mbind = hashlib.sha256(modules_key + bytes.fromhex(m256)).hexdigest()
                modules_info[fname] = {
                    "size": len(mbytes),
                    "sha256": m256,
                    "key_binding": mbind,
                }

    manifest = {
        "kernel": os.path.relpath(kernel_path, root),
        "kernel_immutable_sha256": k_sha256.hex(),
        "kernel_immutable_sha512": k_sha512.hex(),
        "kernel_pubkey_hex": kernel_key.hex(),
        "modules_pubkey_hex": modules_key.hex(),
        "signature_file": os.path.relpath(sig_path, root),
        "modules": modules_info,
    }
    manifest_path = os.path.join(out_dir, "bsot_manifest.json")
    with open(manifest_path, "w", encoding="utf-8") as mf:
        json.dump(manifest, mf, indent=2)

    print(f"Signed manifest written: {manifest_path}")
    print(f"NOVASIG1 written: {sig_path} (kernel sha256={k_sha256.hex()[:16]}...)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
