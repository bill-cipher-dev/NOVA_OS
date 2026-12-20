#ifndef NOVA_BSOT_INTEGRITY_H
#define NOVA_BSOT_INTEGRITY_H

#include <stdint.h>
#include <stddef.h>

typedef struct {
    uint8_t  kernel_sha256[32];
    uint8_t  kernel_sha512[64];
    uint32_t module_count;
    int      all_modules_hashed;
} bsot_hash_report_t;

void bsot_sha256(const uint8_t *data, size_t len, uint8_t out[32]);
void bsot_sha512(const uint8_t *data, size_t len, uint8_t out[64]);
int  bsot_verify_all_hashes(uint32_t mboot_info_addr, const uint8_t stage2_sha256[32], bsot_hash_report_t *report);

int  bsot_decode_ed25519_pem(const char *pem, size_t pem_len, uint8_t out_key[32]);
int  bsot_check_signatures(uint32_t mboot_info_addr, const uint8_t kernel_sha256[32]);

int  bsot_detect_tampering(uint32_t mboot_info_addr, const uint8_t baseline_sha256[32]);

#endif
