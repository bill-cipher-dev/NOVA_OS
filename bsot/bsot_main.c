#include "integrity/bsot_integrity.h"

#define COM1_PORT 0x3F8U
#define BSOT_CURRENT_SEC_VERSION 1U
#define BSOT_MIN_SEC_VERSION     1U

extern uint8_t __kernel_start[];
extern uint8_t __kernel_end[];
extern uintptr_t __stack_chk_guard;

typedef struct {
    uint8_t  hash_ok;
    uint8_t  tamper_ok;
    int32_t  sig_status;
    uint8_t  paging_ok;
    uint32_t module_count;
    uint32_t sec_version;
    uint32_t min_sec_version;
    uint64_t kernel_bytes;
    uint8_t  canary_ok;
} bsot_telemetry_t;

/* Rust FFI entry points in bsot/ai_preboot, bsot/policy_engine, bsot/secure_log */
extern uint32_t bsot_ai_preboot_score(const bsot_telemetry_t *t);
extern int32_t  bsot_policy_evaluate(int32_t hash_ok, int32_t sig_status, int32_t tamper_ok, uint32_t sec_version, uint32_t risk_score);
extern uint32_t bsot_audit_append(uint32_t stage, uint32_t risk_score, int32_t decision, const uint8_t *digest_ptr);

static inline void outb(uint16_t port, uint8_t val) {
    __asm__ volatile("outb %0, %1" : : "a"(val), "Nd"(port));
}

static inline uint8_t inb(uint16_t port) {
    uint8_t ret;
    __asm__ volatile("inb %1, %0" : "=a"(ret) : "Nd"(port));
    return ret;
}

static void serial_puts(const char *s) {
    while (*s != '\0') {
        if (*s == '\n') {
            while ((inb(COM1_PORT + 5) & 0x20U) == 0U) {}
            outb(COM1_PORT, '\r');
        }
        while ((inb(COM1_PORT + 5) & 0x20U) == 0U) {}
        outb(COM1_PORT, (uint8_t)*s++);
    }
}

static void serial_put_u32(uint32_t v) {
    char buf[12];
    int idx = 0;
    if (v == 0U) {
        serial_puts("0");
        return;
    }
    while (v > 0U && idx < 11) {
        buf[idx++] = (char)('0' + (v % 10U));
        v /= 10U;
    }
    while (idx > 0) {
        char c[2] = { buf[--idx], '\0' };
        serial_puts(c);
    }
}

static void serial_put_hex8(uint8_t v) {
    static const char hex[] = "0123456789abcdef";
    char buf[3] = { hex[(v >> 4) & 0xFU], hex[v & 0xFU], '\0' };
    serial_puts(buf);
}

int bsot_main(uint32_t magic, uint32_t mboot_info_addr, const uint8_t stage2_sha256[32]) {
    (void)magic;
    serial_puts("[BSOT_C] Starting Pre-Kernel Integrity -> AI -> Policy -> Audit...\n");

    bsot_hash_report_t hash_rep;
    int hash_rc = bsot_verify_all_hashes(mboot_info_addr, stage2_sha256, &hash_rep);
    int sig_rc = bsot_check_signatures(mboot_info_addr, hash_rep.kernel_sha256);
    int tamper_rc = bsot_detect_tampering(mboot_info_addr, stage2_sha256);

    serial_puts("[BSOT_C] SHA-512=");
    for (size_t i = 0; i < 8; i++) serial_put_hex8(hash_rep.kernel_sha512[i]);
    serial_puts("... Modules=");
    serial_put_u32(hash_rep.module_count);
    serial_puts(" SigStatus=");
    serial_puts(sig_rc == 0 ? "VERIFIED" : (sig_rc == 1 ? "UNSIGNED_DEV" : "INVALID"));
    serial_puts(" Tamper=");
    serial_puts(tamper_rc == 0 ? "CLEAN\n" : "DETECTED\n");

    bsot_telemetry_t telemetry;
    telemetry.hash_ok = (hash_rc == 0) ? 1 : 0;
    telemetry.tamper_ok = (tamper_rc == 0) ? 1 : 0;
    telemetry.sig_status = sig_rc;
    telemetry.paging_ok = (tamper_rc == 0) ? 1 : 0;
    telemetry.module_count = hash_rep.module_count;
    telemetry.sec_version = BSOT_CURRENT_SEC_VERSION;
    telemetry.min_sec_version = BSOT_MIN_SEC_VERSION;
    telemetry.kernel_bytes = (uint64_t)((uintptr_t)__kernel_end - (uintptr_t)__kernel_start);
    telemetry.canary_ok = (__stack_chk_guard != 0ULL) ? 1 : 0;

    uint32_t risk_score = bsot_ai_preboot_score(&telemetry);
    int32_t decision = bsot_policy_evaluate(
        telemetry.hash_ok,
        sig_rc,
        telemetry.tamper_ok,
        telemetry.sec_version,
        risk_score
    );

    uint32_t audit_cnt = bsot_audit_append(1U, risk_score, decision, hash_rep.kernel_sha256);

    serial_puts("[BSOT_C] AI Preboot Risk=");
    serial_put_u32(risk_score);
    serial_puts("/100 Decision=");
    serial_puts(decision == 0 ? "ALLOW" : (decision == 1 ? "RESTRICTED" : (decision == 2 ? "RECOVERY" : "HALT")));
    serial_puts(" AuditSeq=");
    serial_put_u32(audit_cnt);
    serial_puts("\n");

    return (decision <= 1) ? 0 : -1;
}
