/*
 * NOVA_OS - include/error_codes.h
 * Standard Unified Error Codes for Microkernel Core, Services, and Drivers.
 */

#ifndef NOVA_ERROR_CODES_H
#define NOVA_ERROR_CODES_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef int64_t nova_err_t;

/* ─── Success ────────────────────────────────────────── */
#define NOVA_OK                   0

/* ─── General Errors (-1 to -19) ─────────────────────── */
#define NOVA_ERR_INVALID_ARG     -1   /* Bad argument value */
#define NOVA_ERR_NO_PERMISSION   -2   /* Capability rights insufficient */
#define NOVA_ERR_NO_MEMORY       -3   /* Physical frame / heap exhausted */
#define NOVA_ERR_TRY_AGAIN       -4   /* Transient: retry operation */
#define NOVA_ERR_TIMED_OUT       -5   /* Operation exceeded deadline */
#define NOVA_ERR_NOT_FOUND       -6   /* Object / PID / File not found */
#define NOVA_ERR_ALREADY_EXISTS  -7   /* Duplicate registration */
#define NOVA_ERR_OVERFLOW        -8   /* Integer / buffer overflow */
#define NOVA_ERR_UNDERFLOW       -9   /* Buffer empty */
#define NOVA_ERR_NOT_SUPPORTED   -10  /* Feature or opcode not implemented */

/* ─── IPC Errors (-20 to -29) ────────────────────────── */
#define NOVA_ERR_IPC_DEADLOCK    -20  /* Circular IPC dependency detected */
#define NOVA_ERR_IPC_BAD_EP      -21  /* Endpoint not registered or invalid */
#define NOVA_ERR_IPC_MSG_TOO_BIG -22  /* Payload exceeds message window */
#define NOVA_ERR_IPC_BAD_BADGE   -23  /* Badge mismatch or forgery attempt */

/* ─── Capability Errors (-30 to -39) ─────────────────── */
#define NOVA_ERR_CAP_EXHAUSTED   -30  /* Per-process cap table full */
#define NOVA_ERR_CAP_REVOKED     -31  /* Capability already revoked */
#define NOVA_ERR_CAP_NO_DERIVE   -32  /* GRANT right not present */

/* ─── Memory Errors (-40 to -49) ─────────────────────── */
#define NOVA_ERR_PAGE_FAULT      -40  /* Address not mapped */
#define NOVA_ERR_DOUBLE_FAULT    -41  /* Double fault (fatal) */
#define NOVA_ERR_MAP_CONFLICT    -42  /* Virtual address already mapped */
#define NOVA_ERR_ALIGNMENT       -43  /* Misaligned address */

/* ─── Process & Scheduling Errors (-50 to -59) ───────── */
#define NOVA_ERR_PROC_DEAD       -50  /* Target process has exited */
#define NOVA_ERR_PROC_ZOMBIE     -51  /* Process awaiting cleanup */
#define NOVA_ERR_PROC_TABLE_FULL -52  /* Max process limit reached */

/* ─── Hardware & Drivers Errors (-60 to -69) ─────────── */
#define NOVA_ERR_HW_FAULT        -60  /* Hardware exception / timeout */
#define NOVA_ERR_IO_ERROR        -61  /* Port / MMIO access failure */
#define NOVA_ERR_IRQ_BUSY        -62  /* IRQ line already bound */

/* ─── GUI & Compositor Errors (-70 to -79) ───────────── */
#define NOVA_ERR_SURFACE_INVALID -70  /* Surface handle invalid */
#define NOVA_ERR_SURFACE_BOUNDS  -71  /* Drawing outside surface bounds */
#define NOVA_ERR_DISPLAY_INIT    -72  /* Framebuffer init failure */

/* ─── AI & Security Errors (-80 to -89) ──────────────── */
#define NOVA_ERR_SECURITY_VIOL   -80  /* Security policy breach */
#define NOVA_ERR_ANOMALY         -81  /* Anomalous behavior pattern detected */
#define NOVA_ERR_QUARANTINED     -82  /* Process isolated by Sentinel */

#ifdef __cplusplus
}
#endif

#endif /* NOVA_ERROR_CODES_H */
