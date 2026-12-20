/*
 * NOVA_OS Syscall ABI Header
 * Architecture: x86_64 — syscall/sysretq path (MSR_LSTAR)
 *
 * Register Convention (x86_64 fast syscall):
 *   rax = syscall number (input) / return status (output; negative codes from error_codes.h)
 *   rbx = arg1
 *   r10 = arg2 (preserved across CPU syscall instruction; rcx holds return RIP)
 *   rdx = arg3
 *   r8  = arg4
 *   r9  = arg5
 *
 * Full ABI table & copy_from_user/copy_to_user guards: docs/SYSCALL_ABI.md
 */

#ifndef NOVA_SYSCALLS_H
#define NOVA_SYSCALLS_H

#include "types.h"

/* Core Scheduler */
#define SYS_YIELD             0
#define SYS_EXIT              1

/* Serial / VGA & Hardware Port I/O */
#define SYS_PRINT_CHAR        2
#define SYS_SEND              3
#define SYS_RECV              4
#define SYS_INB               5
#define SYS_OUTB              6

/* IRQ & Memory Management */
#define SYS_BIND_IRQ          7
#define SYS_ALLOC_FRAME       8
#define SYS_MAP_FRAME         9
#define SYS_UNMAP_FRAME      10

/* Process & Fault Management */
#define SYS_SPAWN            11
#define SYS_STATUS           12
#define SYS_KILL             13
#define SYS_REGISTER_FAULT   14
#define SYS_GET_FAULT_INFO   15
#define SYS_RESUME_PROCESS   16
#define SYS_MAP_REMOTE_FRAME 17

/* Register-Based IPC & Capabilities */
#define SYS_SEND_MSG         18
#define SYS_RECV_MSG         19
#define SYS_MINT_BADGE       20
#define SYS_REVOKE           21

/* SMP */
#define SYS_SMP_PING         22

/* Planned Extended Subsystem Syscalls (23..35) */
#define SYS_CREATE_SURFACE   23
#define SYS_DESTROY_SURFACE  24
#define SYS_UPDATE_SURFACE   25
#define SYS_ATTACH_INPUT     26
#define SYS_GET_INPUT_EVENT  27
#define SYS_RECOVERY_SNAPSHOT 28
#define SYS_RECOVERY_RESTORE 29
#define SYS_AI_NOTIFY        30
#define SYS_PCI_READ_CONFIG  31
#define SYS_PCI_WRITE_CONFIG 32
#define SYS_STORAGE_READ     33
#define SYS_STORAGE_WRITE    34
#define SYS_NET_PACKET_OP    35

/* On-Demand Network Policy operations for SYS_NET_PACKET_OP */
#define NOVA_NET_OP_QUERY    0L
#define NOVA_NET_OP_ENABLE   1L
#define NOVA_NET_OP_DISABLE  2L
#define NOVA_NET_OP_PACKET   3L

static inline long nova_syscall0(long nr) {
    long ret;
    __asm__ volatile("syscall" : "=a"(ret) : "a"(nr) : "memory", "rcx", "r11");
    return ret;
}

static inline long nova_syscall1(long nr, long a1) {
    long ret;
    __asm__ volatile("syscall" : "=a"(ret) : "a"(nr), "b"(a1) : "memory", "rcx", "r11");
    return ret;
}

static inline long nova_syscall2(long nr, long a1, long a2) {
    long ret;
    register long r10 __asm__("r10") = a2;
    __asm__ volatile("syscall"
        : "=a"(ret)
        : "a"(nr), "b"(a1), "r"(r10)
        : "memory", "rcx", "r11");
    return ret;
}

static inline long nova_syscall3(long nr, long a1, long a2, long a3) {
    long ret;
    register long r10 __asm__("r10") = a2;
    __asm__ volatile("syscall"
        : "=a"(ret)
        : "a"(nr), "b"(a1), "r"(r10), "d"(a3)
        : "memory", "rcx", "r11");
    return ret;
}

static inline long nova_syscall4(long nr, long a1, long a2, long a3, long a4) {
    long ret;
    register long r10 __asm__("r10") = a2;
    register long r8  __asm__("r8")  = a4;
    __asm__ volatile("syscall"
        : "=a"(ret)
        : "a"(nr), "b"(a1), "r"(r10), "d"(a3), "r"(r8)
        : "memory", "rcx", "r11");
    return ret;
}

static inline long nova_syscall5(long nr, long a1, long a2, long a3, long a4, long a5) {
    long ret;
    register long r10 __asm__("r10") = a2;
    register long r8  __asm__("r8")  = a4;
    register long r9  __asm__("r9")  = a5;
    __asm__ volatile("syscall"
        : "=a"(ret)
        : "a"(nr), "b"(a1), "r"(r10), "d"(a3), "r"(r8), "r"(r9)
        : "memory", "rcx", "r11");
    return ret;
}

#define nova_print(ch)          nova_syscall1(SYS_PRINT_CHAR, (long)(ch))
#define nova_yield()            nova_syscall0(SYS_YIELD)
#define nova_exit(code)         nova_syscall1(SYS_EXIT, (long)(code))
#define nova_smp_ping()         nova_syscall0(SYS_SMP_PING)

#endif /* NOVA_SYSCALLS_H */
