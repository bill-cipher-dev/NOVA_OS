/*
 * NOVA_OS Core Type Definitions
 * Canonical types for Capabilities, IPC, and Kernel Objects
 */

#ifndef NOVA_TYPES_H
#define NOVA_TYPES_H

#include <stdint.h>
#include <stddef.h>

/* ─── Primitive Aliases ──────────────────────────────── */
typedef uint64_t nova_pid_t;     /* Process Identifier */
typedef uint64_t nova_capid_t;   /* Capability Identifier */
typedef uint64_t nova_badge_t;   /* IPC Badge (unforgeable label) */
typedef uint64_t nova_rights_t;  /* Capability Rights Bitmask */
typedef uint64_t nova_objid_t;   /* Kernel Object Identifier */
typedef uint64_t nova_phys_t;    /* Physical Address */
typedef uint64_t nova_virt_t;    /* Virtual Address */

/* ─── Capability Rights Bits ─────────────────────────── */
#define NOVA_RIGHT_NONE      0x00000000ULL
#define NOVA_RIGHT_READ      0x00000001ULL
#define NOVA_RIGHT_WRITE     0x00000002ULL
#define NOVA_RIGHT_EXEC      0x00000004ULL
#define NOVA_RIGHT_GRANT     0x00000008ULL  /* Can delegate to another process */
#define NOVA_RIGHT_REVOKE    0x00000010ULL  /* Can revoke children */
#define NOVA_RIGHT_ALL       0x0000001FULL

/* ─── Kernel Object Types ────────────────────────────── */
typedef enum {
    NOVA_OBJ_NONE        = 0,
    NOVA_OBJ_FRAME       = 1,   /* Physical memory frame */
    NOVA_OBJ_PAGE_TABLE  = 2,   /* Page table node */
    NOVA_OBJ_ENDPOINT    = 3,   /* IPC Endpoint */
    NOVA_OBJ_THREAD      = 4,   /* Thread/Process control */
    NOVA_OBJ_IRQ         = 5,   /* IRQ Control Object */
    NOVA_OBJ_IO_PORT     = 6,   /* I/O Port Range */
    NOVA_OBJ_UNTYPED     = 7,   /* Untyped memory (seL4 style) */
} nova_obj_type_t;

/* ─── Capability Descriptor ──────────────────────────── */
typedef struct {
    nova_capid_t   cap_id;      /* Unique capability slot ID */
    nova_capid_t   parent_id;   /* CDT parent (0 = root) */
    nova_objid_t   object;      /* Kernel object this cap refers to */
    nova_rights_t  rights;      /* Permitted operations */
    nova_badge_t   badge;       /* Unforgeable IPC label */
} nova_cap_t;

/* ─── IPC Message (Multi-Register) ──────────────────────
 *  Transferred via registers, zero-copy:
 *    rax = tag/syscall return
 *    rbx = word0
 *    rdx = word1
 *    r8  = word2
 *    r9  = badge (recv only)
 * ─────────────────────────────────────────────────────── */
typedef struct {
    uint64_t tag;    /* Message opcode / discriminant */
    uint64_t word0;  /* First payload word */
    uint64_t word1;  /* Second payload word */
    uint64_t word2;  /* Third payload word */
    uint64_t badge;  /* Sender badge (receive only) */
} nova_msg_t;

/* ─── Process State ──────────────────────────────────── */
typedef enum {
    NOVA_PROC_RUNNING   = 0,
    NOVA_PROC_READY     = 1,
    NOVA_PROC_BLOCKED   = 2,
    NOVA_PROC_DEAD      = 3,
    NOVA_PROC_ZOMBIE    = 4,
} nova_proc_state_t;

/* ─── Input Events & Coordinates ─────────────────────── */
typedef enum {
    NOVA_EVENT_NONE        = 0,
    NOVA_EVENT_KEY_DOWN    = 1,
    NOVA_EVENT_KEY_UP      = 2,
    NOVA_EVENT_MOUSE_MOVE  = 3,
    NOVA_EVENT_MOUSE_DOWN  = 4,
    NOVA_EVENT_MOUSE_UP    = 5,
    NOVA_EVENT_MOUSE_SCROLL= 6,
} nova_event_type_t;

typedef struct {
    uint32_t type;         /* nova_event_type_t */
    uint32_t keycode;      /* Key code or char */
    uint32_t modifiers;    /* Shift=1, Ctrl=2, Alt=4, Caps=8 */
    int32_t  mouse_x;      /* Virtual screen X */
    int32_t  mouse_y;      /* Virtual screen Y */
    int32_t  delta_x;      /* Relative movement X */
    int32_t  delta_y;      /* Relative movement Y */
    uint32_t buttons;      /* Bit 0=Left, Bit 1=Right, Bit 2=Middle */
    int32_t  scroll_delta; /* Scroll wheel delta */
} nova_input_event_t;

/* ─── GUI Surface Rectangle ──────────────────────────── */
typedef struct {
    uint32_t surface_id;
    int32_t  x;
    int32_t  y;
    uint32_t width;
    uint32_t height;
    uint32_t flags;        /* 1=Floating, 2=Tiled, 4=Visible, 8=Decorated */
} nova_surface_desc_t;

/* ─── Error Codes — see error_codes.h for full list ───── */
#define NOVA_OK             0LL
#define NOVA_ERR_INVALID   -1LL
#define NOVA_ERR_PERM      -2LL
#define NOVA_ERR_NOMEM     -3LL
#define NOVA_ERR_AGAIN     -4LL

#endif /* NOVA_TYPES_H */
