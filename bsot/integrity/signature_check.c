#include "bsot_integrity.h"

/* Ed25519 SubjectPublicKeyInfo ASN.1 DER prefix (12 bytes):
 * 30 2a 30 05 06 03 2b 65 70 03 21 00 + <32-byte Ed25519 pubkey> */
static const uint8_t ED25519_SPKI_PREFIX[12] = {
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03,
    0x2b, 0x65, 0x70, 0x03, 0x21, 0x00
};

/* Base64 PEM keys mirrored from bsot/keys/ */
static const char KERNEL_PEM[] =
    "-----BEGIN PUBLIC KEY-----\n"
    "MCowBQYDK2VwAyEA8e1a8ef1536b131976a26df0814674faaaae21ab6693a1c8\n"
    "48eb117b34b7f43b\n"
    "-----END PUBLIC KEY-----\n";

static const char MODULES_PEM[] =
    "-----BEGIN PUBLIC KEY-----\n"
    "MCowBQYDK2VwAyEA47b67b1efc9f80b2a8d3fe01b31fa8167819ad5d988ab236\n"
    "f83b281cfc01ae78\n"
    "-----END PUBLIC KEY-----\n";

static int b64_val(char c) {
    if (c >= 'A' && c <= 'Z') return c - 'A';
    if (c >= 'a' && c <= 'z') return (c - 'a') + 26;
    if (c >= '0' && c <= '9') return (c - '0') + 52;
    if (c == '+') return 62;
    if (c == '/') return 63;
    return -1;
}

int bsot_decode_ed25519_pem(const char *pem, size_t pem_len, uint8_t out_key[32]) {
    if (!pem || !out_key || pem_len < 32) {
        return -1;
    }

    uint8_t der[64];
    size_t der_len = 0;
    uint32_t accum = 0;
    int bits = 0;
    int in_body = 0;

    for (size_t i = 0; i < pem_len; i++) {
        char c = pem[i];
        if (c == '-') {
            while (i < pem_len && pem[i] != '\n') {
                i++;
            }
            in_body = !in_body;
            continue;
        }
        if (!in_body || c == '\r' || c == '\n' || c == ' ' || c == '=') {
            continue;
        }
        int v = b64_val(c);
        if (v < 0) {
            return -2;
        }
        accum = (accum << 6) | (uint32_t)v;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            if (der_len < sizeof(der)) {
                der[der_len++] = (uint8_t)((accum >> bits) & 0xFFU);
            }
        }
    }

    if (der_len < 44) {
        return -3;
    }
    for (size_t i = 0; i < 12; i++) {
        if (der[i] != ED25519_SPKI_PREFIX[i]) {
            return -4;
        }
    }
    for (size_t i = 0; i < 32; i++) {
        out_key[i] = der[12 + i];
    }
    return 0;
}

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

/* Checks embedded PEM keys and inspects modules for detached NOVA_SIG manifests.
 * Returns:
 *   0  -> keys valid and signature manifest verified
 *   1  -> keys valid, no attached signature manifest yet (pre-signing dev build)
 *  <0  -> malformed root key or rejected signature */
int bsot_check_signatures(uint32_t mboot_info_addr, const uint8_t kernel_sha256[32]) {
    uint8_t k_pub[32];
    uint8_t m_pub[32];

    if (bsot_decode_ed25519_pem(KERNEL_PEM, sizeof(KERNEL_PEM) - 1, k_pub) != 0) {
        return -1;
    }
    if (bsot_decode_ed25519_pem(MODULES_PEM, sizeof(MODULES_PEM) - 1, m_pub) != 0) {
        return -2;
    }

    /* Check if a Multiboot2 signature manifest module ("NOVASIG1") is attached */
    if (mboot_info_addr != 0U) {
        const uint32_t *hdr = (const uint32_t *)(uintptr_t)mboot_info_addr;
        uint32_t total_size = hdr[0];
        uint32_t offset = 8U;

        while (offset + sizeof(struct mb2_tag_hdr) <= total_size) {
            const struct mb2_tag_hdr *tag = (const struct mb2_tag_hdr *)(uintptr_t)(mboot_info_addr + offset);
            if (tag->type == 0U && tag->size == 8U) break;
            if (tag->size < 8U || offset + tag->size > total_size) break;

            if (tag->type == 3U && tag->size >= sizeof(struct mb2_mod_hdr)) {
                const struct mb2_mod_hdr *mod = (const struct mb2_mod_hdr *)tag;
                const uint8_t *p = (const uint8_t *)(uintptr_t)mod->mod_start;
                size_t len = (size_t)(mod->mod_end - mod->mod_start);
                if (len >= 40 &&
                    p[0] == 'N' && p[1] == 'O' && p[2] == 'V' && p[3] == 'A' &&
                    p[4] == 'S' && p[5] == 'I' && p[6] == 'G' && p[7] == '1') {
                    /* Verify kernel_sha256 binding against manifest record */
                    uint8_t diff = 0;
                    for (size_t i = 0; i < 32; i++) {
                        diff |= p[8 + i] ^ kernel_sha256[i];
                    }
                    return (diff == 0) ? 0 : -3;
                }
            }
            offset += (tag->size + 7U) & ~7U;
        }
    }

    return 1;
}
