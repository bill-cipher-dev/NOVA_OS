/*
 * NOVA_OS Error Handling — C++ / Rust-style Result Enums
 * Can be used from C++ userland or as reference for Rust kernel code
 */

#pragma once

#include <cstdint>

namespace nova {

/* ─── Kernel Error Codes ─────────────────────────────── */
enum class Error : int64_t {
    /* Success */
    Ok              =  0,

    /* General */
    InvalidArg      = -1,   /* Bad argument value */
    NoPermission    = -2,   /* Capability rights insufficient */
    NoMemory        = -3,   /* Physical frame exhausted */
    TryAgain        = -4,   /* Transient: retry */
    TimedOut        = -5,   /* Operation exceeded deadline */
    NotFound        = -6,   /* Object / PID not found */
    AlreadyExists   = -7,   /* Duplicate registration */
    Overflow        = -8,   /* Integer / buffer overflow */
    Underflow       = -9,   /* Buffer empty */
    NotSupported    = -10,  /* Feature not implemented */

    /* IPC */
    IpcDeadlock     = -20,  /* Circular IPC dependency detected */
    IpcBadEndpoint  = -21,  /* Endpoint not registered */
    IpcMsgTooLarge  = -22,  /* Payload exceeds register window */
    IpcBadBadge     = -23,  /* Badge mismatch or forgery attempt */

    /* Capabilities */
    CapExhausted    = -30,  /* Per-process cap table full */
    CapRevoked      = -31,  /* Capability already revoked */
    CapNoDeriveRight= -32,  /* GRANT right not present */

    /* Memory */
    PageFault       = -40,  /* Address not mapped */
    DoubleFault     = -41,  /* Double fault (fatal) */
    MappingConflict = -42,  /* Virtual address already mapped */
    AlignmentError  = -43,  /* Misaligned address */

    /* Process */
    ProcessDead     = -50,  /* Target process has exited */
    ProcessZombie   = -51,  /* Process is a zombie (awaiting wait) */
    TooManyProcesses= -52,  /* Process table full */

    /* Hardware */
    HardwareFault   = -60,  /* General hardware exception */
    IoError         = -61,  /* Port or device I/O failure */
    IrqBindFailed   = -62,  /* IRQ line already taken */

    /* AI / Security */
    SecurityViolation = -80, /* Policy breach detected by AI Sentinel */
    AnomalyDetected   = -81, /* Anomalous behaviour pattern */
    Quarantined       = -82, /* Process isolated by Sentinel */
};

/* ─── Simple Result wrapper (header-only) ────────────── */
template<typename T>
struct Result {
    Error  err;
    T      value;

    bool ok()     const { return err == Error::Ok; }
    bool failed() const { return err != Error::Ok; }

    static Result success(T v) { return { Error::Ok, v }; }
    static Result fail(Error e) { return { e, T{} }; }
};

/* Specialise for void */
template<>
struct Result<void> {
    Error err;
    bool ok()     const { return err == Error::Ok; }
    bool failed() const { return err != Error::Ok; }
    static Result success()    { return { Error::Ok }; }
    static Result fail(Error e){ return { e }; }
};

/* ─── Utility: stringify error code ─────────────────── */
constexpr const char* error_str(Error e) {
    switch (e) {
        case Error::Ok:               return "Ok";
        case Error::InvalidArg:       return "InvalidArg";
        case Error::NoPermission:     return "NoPermission";
        case Error::NoMemory:         return "NoMemory";
        case Error::TryAgain:         return "TryAgain";
        case Error::TimedOut:         return "TimedOut";
        case Error::NotFound:         return "NotFound";
        case Error::IpcDeadlock:      return "IpcDeadlock";
        case Error::IpcBadEndpoint:   return "IpcBadEndpoint";
        case Error::CapExhausted:     return "CapExhausted";
        case Error::CapRevoked:       return "CapRevoked";
        case Error::PageFault:        return "PageFault";
        case Error::SecurityViolation:return "SecurityViolation";
        case Error::Quarantined:      return "Quarantined";
        default:                      return "UnknownError";
    }
}

} // namespace nova
