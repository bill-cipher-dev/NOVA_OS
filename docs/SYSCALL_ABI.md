# NOVA_OS x86_64 Syscall ABI & Error Reference

## Register Calling Convention (`SYSCALL / SYSRETQ` via `IA32_LSTAR`)
- **Input:** `rax` = syscall number, `rbx` = `arg1`, `r10` = `arg2` (stub moves `r10` into internal `rcx`), `rdx` = `arg3`, `r8` = `arg4`, `r9` = `arg5`.
- **Output:** `rax` = status / return value (additional outputs noted below; `rcx` and `r11` are hardware-clobbered by `syscall`).
- **User Pointer Guard (`copy_from_user` / `copy_to_user`):** All userland buffers must reside within `[0x0020_0000 .. 0x7200_0000_0000)` without integer overflow, with every touched 4KB page translated and verified for `PRESENT | USER_ACCESSIBLE` (plus `WRITABLE` for `copy_to_user`).

## Implemented Kernel Syscalls (`core/src/idt.rs`)
| `#` | Name (`include/syscalls.h`) | Arguments (`rbx`, `r10`, `rdx`, `r8`, `r9`) | Capability / Security Check |
|---:|---|---|---|
| `0` | `SYS_YIELD` | `—` | Preemptive / cooperative yield |
| `1` | `SYS_EXIT` | `rbx=code` | Marks current Ring 3 process terminated |
| `2` | `SYS_PRINT_CHAR` | `rbx=ascii_byte` | Writes serial/debug byte |
| `3` | `SYS_SEND` | `rbx=ep_h, r10=byte, rdx=cap_h` | `Rights::SEND` (+ optional delegation) |
| `4` | `SYS_RECV` | `rbx=ep_h, r10=non_block` | `Rights::RECEIVE` -> `rax=status, rbx=byte` |
| `5` | `SYS_INB` | `rbx=io_cap_h` | `ObjectId::io_port`, `Rights::READ` |
| `6` | `SYS_OUTB` | `rbx=io_cap_h, r10=val` | `ObjectId::io_port`, `Rights::WRITE` |
| `7` | `SYS_BIND_IRQ` | `rbx=irq_h, r10=ep_h` | `ObjectId::irq`, `Rights::READ` + `SEND` |
| `8` | `SYS_ALLOC_FRAME` | `—` | Returns 4KB physical frame capability |
| `9` | `SYS_MAP_FRAME` | `rbx=frame_h, r10=va, rdx=writable` | Page-aligned VA, `W^X` checked |
| `10` | `SYS_UNMAP_FRAME` | `rbx=va` | Unmaps user 4KB page + TLB flush |
| `11` | `SYS_SPAWN` | `rbx=frame_h, r10=init_cap_h` | Isolated `P4` process creation |
| `12` | `SYS_STATUS` | `rbx=proc_h` | `ObjectId::process`, `Rights::READ` |
| `13` | `SYS_KILL` | `rbx=proc_h` | `ObjectId::process`, `Rights::WRITE` |
| `14` | `SYS_REGISTER_FAULT` | `rbx=proc_h, r10=ep_h` | `process(WRITE)` + `endpoint(SEND)` |
| `15` | `SYS_GET_FAULT_INFO` | `rbx=proc_h` | `rax=fault_addr, rbx=fault_code` |
| `16` | `SYS_RESUME_PROCESS` | `rbx=proc_h` | `ObjectId::process`, `Rights::WRITE` |
| `17` | `SYS_MAP_REMOTE_FRAME` | `rbx=proc_h, r10=frm_h, rdx=va, r8=wr` | Remote demand-paging frame map |
| `18` | `SYS_SEND_MSG` | `rbx=ep_h, r10=tag, rdx=d0, r8=d1, r9=cap` | Register IPC + badge inheritance |
| `19` | `SYS_RECV_MSG` | `rbx=ep_h, r10=non_block` | `rax=st, rbx=tag, r10/rcx=d0, rdx=d1, r8=badge` |
| `20` | `SYS_MINT_BADGE` | `rbx=cap_h, r10=badge` | Derives child capability in CDT |
| `21` | `SYS_REVOKE` | `rbx=cap_h` | Cascading CDT subtree revocation |
| `22` | `SYS_SMP_PING` | `—` | Sends APIC IPI `0x40` to Core 1 |
| `33` | `SYS_STORAGE_READ` | `rbx=lba, r10=user_buf, rdx=cap_h` | `storage_dev(READ)`, `lba 2..255`, `copy_to_user(512)` |
| `34` | `SYS_STORAGE_WRITE` | `rbx=lba, r10=user_buf, rdx=cap_h` | `storage_dev(WRITE)`, `lba 18..255`, `copy_from_user(512)` |
| `35` | `SYS_NET_PACKET_OP` | `rbx=op (0..3), r10=cap_h` | `network_if` (`ON_DEMAND_ONLY` + `Bus Master`) |

*(Reserved/planned userland-only numbers `23..32` in `syscalls.h` are not dispatched in `idt.rs`.)*

## Unified Error Codes (`include/error_codes.h`)
| Range | Code Constants | Description |
|---|---|---|
| `0` | `NOVA_OK` | Success |
| `-1..-10` | `NOVA_ERR_INVALID_ARG` (`-1`), `NO_PERMISSION` (`-2`), `NO_MEMORY` (`-3`), `OVERFLOW` (`-8`) | Validation / access failure |
| `-20..-23` | `NOVA_ERR_IPC_DEADLOCK` (`-20`), `BAD_EP` (`-21`), `BAD_BADGE` (`-23`) | IPC failures |
| `-30..-32` | `NOVA_ERR_CAP_EXHAUSTED` (`-30`), `REVOKED` (`-31`), `NO_DERIVE` (`-32`) | Capability errors |
| `-40..-43` | `NOVA_ERR_PAGE_FAULT` (`-40`), `MAP_CONFLICT` (`-42`), `ALIGNMENT` (`-43`) | Memory / `copy_*_user` errors |
| `-60..-62` | `NOVA_ERR_HW_FAULT` (`-60`), `IO_ERROR` (`-61`), `IRQ_BUSY` (`-62`) | ATA / IRQ / hardware I/O errors |
| `-80..-82` | `NOVA_ERR_SECURITY_VIOL` (`-80`), `ANOMALY` (`-81`), `QUARANTINED` (`-82`) | AI Sentinel / security alerts |
