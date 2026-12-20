#include "bsot_integrity.h"

extern int paging_verify_isolation(void);

extern uint8_t __kernel_start[];
extern uint8_t __text_start[];
extern uint8_t __text_end[];
extern uint8_t __rodata_start[];
extern uint8_t __rodata_end[];
extern uint8_t __kernel_end[];

struct mb2_tag_hdr {
    uint32_t type;
    uint32_t size;
};

struct mb2_mod_hdr {
    uint32_t type;
    uint32_t size;
    uint32_t mod_start;
    uint32_t mod_end;
};

int bsot_detect_tampering(uint32_t mboot_info_addr, const uint8_t baseline_sha256[32]) {
    /* 1. Verify hardware W^X, Null Guard, CR0.WP, EFER.NXE, and AI/BSOT isolation */
    if (paging_verify_isolation() != 0) {
        return -1;
    }

    /* 2. Re-hash immutable sections (.text + .rodata) to catch TOCTOU tampering */
    bsot_hash_report_t report;
    if (bsot_verify_all_hashes(mboot_info_addr, baseline_sha256, &report) != 0) {
        return -2;
    }

    /* 3. Verify no Multiboot2 module overlaps kernel physical image [__kernel_start, __kernel_end) */
    uint64_t ks = (uint64_t)(uintptr_t)__kernel_start;
    uint64_t ke = (uint64_t)(uintptr_t)__kernel_end;

    const uint32_t *hdr = (const uint32_t *)(uintptr_t)mboot_info_addr;
    uint32_t total_size = hdr[0];
    uint32_t offset = 8U;

    while (offset + sizeof(struct mb2_tag_hdr) <= total_size) {
        const struct mb2_tag_hdr *tag = (const struct mb2_tag_hdr *)(uintptr_t)(mboot_info_addr + offset);
        if (tag->type == 0U && tag->size == 8U) break;
        if (tag->size < 8U || offset + tag->size > total_size) return -3;

        if (tag->type == 3U && tag->size >= sizeof(struct mb2_mod_hdr)) {
            const struct mb2_mod_hdr *mod = (const struct mb2_mod_hdr *)tag;
            uint64_t ms = (uint64_t)mod->mod_start;
            uint64_t me = (uint64_t)mod->mod_end;
            if (ms < ke && me > ks) {
                return -4;
            }
        }
        offset += (tag->size + 7U) & ~7U;
    }

    return 0;
}
