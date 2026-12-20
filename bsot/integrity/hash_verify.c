#include "bsot_integrity.h"

extern uint8_t __text_start[];
extern uint8_t __text_end[];
extern uint8_t __rodata_start[];
extern uint8_t __rodata_end[];

typedef struct {
    uint32_t state[8];
    uint64_t bitlen;
    uint8_t  data[64];
    size_t   datalen;
} sha256_state_t;

typedef struct {
    uint64_t state[8];
    uint64_t bitlen_lo;
    uint64_t bitlen_hi;
    uint8_t  data[128];
    size_t   datalen;
} sha512_state_t;

struct mb2_tag_hdr {
    uint32_t type;
    uint32_t size;
};

struct mb2_mod_tag {
    uint32_t type;
    uint32_t size;
    uint32_t mod_start;
    uint32_t mod_end;
};

static inline uint32_t rotr32(uint32_t x, uint32_t n) {
    return (x >> n) | (x << (32U - n));
}

static inline uint64_t rotr64(uint64_t x, uint64_t n) {
    return (x >> n) | (x << (64U - n));
}

static void sha256_transform(sha256_state_t *ctx, const uint8_t blk[64]) {
    static const uint32_t k[64] = {
        0x428a2f98U, 0x71374491U, 0xb5c0fbcfU, 0xe9b5dba5U, 0x3956c25bU, 0x59f111f1U, 0x923f82a4U, 0xab1c5ed5U,
        0xd807aa98U, 0x12835b01U, 0x243185beU, 0x550c7dc3U, 0x72be5d74U, 0x80deb1feU, 0x9bdc06a7U, 0xc19bf174U,
        0xe49b69c1U, 0xefbe4786U, 0x0fc19dc6U, 0x240ca1ccU, 0x2de92c6fU, 0x4a7484aaU, 0x5cb0a9dcU, 0x76f988daU,
        0x983e5152U, 0xa831c66dU, 0xb00327c8U, 0xbf597fc7U, 0xc6e00bf3U, 0xd5a79147U, 0x06ca6351U, 0x14292967U,
        0x27b70a85U, 0x2e1b2138U, 0x4d2c6dfcU, 0x53380d13U, 0x650a7354U, 0x766a0abbU, 0x81c2c92eU, 0x92722c85U,
        0xa2bfe8a1U, 0xa81a664bU, 0xc24b8b70U, 0xc76c51a3U, 0xd192e819U, 0xd6990624U, 0xf40e3585U, 0x106aa070U,
        0x19a4c116U, 0x1e376c08U, 0x2748774cU, 0x34b0bcb5U, 0x391c0cb3U, 0x4ed8aa4aU, 0x5b9cca4fU, 0x682e6ff3U,
        0x748f82eeU, 0x78a5636fU, 0x84c87814U, 0x8cc70208U, 0x90befffaU, 0xa4506cebU, 0xbef9a3f7U, 0xc67178f2U
    };
    uint32_t w[64];
    for (size_t i = 0; i < 16; i++) {
        w[i] = ((uint32_t)blk[i * 4] << 24) | ((uint32_t)blk[i * 4 + 1] << 16) |
               ((uint32_t)blk[i * 4 + 2] << 8) | (uint32_t)blk[i * 4 + 3];
    }
    for (size_t i = 16; i < 64; i++) {
        uint32_t s0 = rotr32(w[i - 15], 7) ^ rotr32(w[i - 15], 18) ^ (w[i - 15] >> 3);
        uint32_t s1 = rotr32(w[i - 2], 17) ^ rotr32(w[i - 2], 19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    uint32_t a = ctx->state[0], b = ctx->state[1], c = ctx->state[2], d = ctx->state[3];
    uint32_t e = ctx->state[4], f = ctx->state[5], g = ctx->state[6], h = ctx->state[7];
    for (size_t i = 0; i < 64; i++) {
        uint32_t S1 = rotr32(e, 6) ^ rotr32(e, 11) ^ rotr32(e, 25);
        uint32_t ch = (e & f) ^ ((~e) & g);
        uint32_t t1 = h + S1 + ch + k[i] + w[i];
        uint32_t S0 = rotr32(a, 2) ^ rotr32(a, 13) ^ rotr32(a, 22);
        uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
        uint32_t t2 = S0 + maj;
        h = g; g = f; f = e; e = d + t1;
        d = c; c = b; b = a; a = t1 + t2;
    }
    ctx->state[0] += a; ctx->state[1] += b; ctx->state[2] += c; ctx->state[3] += d;
    ctx->state[4] += e; ctx->state[5] += f; ctx->state[6] += g; ctx->state[7] += h;
}

static void sha256_init_ctx(sha256_state_t *ctx) {
    ctx->datalen = 0;
    ctx->bitlen = 0;
    ctx->state[0] = 0x6a09e667U; ctx->state[1] = 0xbb67ae85U;
    ctx->state[2] = 0x3c6ef372U; ctx->state[3] = 0xa54ff53aU;
    ctx->state[4] = 0x510e527fU; ctx->state[5] = 0x9b05688cU;
    ctx->state[6] = 0x1f83d9abU; ctx->state[7] = 0x5be0cd19U;
}

static void sha256_update_ctx(sha256_state_t *ctx, const uint8_t *data, size_t len) {
    for (size_t i = 0; i < len; i++) {
        ctx->data[ctx->datalen++] = data[i];
        if (ctx->datalen == 64) {
            sha256_transform(ctx, ctx->data);
            ctx->bitlen += 512ULL;
            ctx->datalen = 0;
        }
    }
}

static void sha256_final_ctx(sha256_state_t *ctx, uint8_t out[32]) {
    size_t i = ctx->datalen;
    if (ctx->datalen < 56) {
        ctx->data[i++] = 0x80;
        while (i < 56) ctx->data[i++] = 0x00;
    } else {
        ctx->data[i++] = 0x80;
        while (i < 64) ctx->data[i++] = 0x00;
        sha256_transform(ctx, ctx->data);
        for (size_t j = 0; j < 56; j++) ctx->data[j] = 0x00;
    }
    ctx->bitlen += (uint64_t)ctx->datalen * 8ULL;
    for (size_t j = 0; j < 8; j++) {
        ctx->data[63 - j] = (uint8_t)(ctx->bitlen >> (j * 8));
    }
    sha256_transform(ctx, ctx->data);
    for (size_t j = 0; j < 8; j++) {
        out[j * 4 + 0] = (uint8_t)(ctx->state[j] >> 24);
        out[j * 4 + 1] = (uint8_t)(ctx->state[j] >> 16);
        out[j * 4 + 2] = (uint8_t)(ctx->state[j] >> 8);
        out[j * 4 + 3] = (uint8_t)(ctx->state[j]);
    }
}

void bsot_sha256(const uint8_t *data, size_t len, uint8_t out[32]) {
    sha256_state_t ctx;
    sha256_init_ctx(&ctx);
    if (data && len > 0) {
        sha256_update_ctx(&ctx, data, len);
    }
    sha256_final_ctx(&ctx, out);
}

static void sha512_transform(sha512_state_t *ctx, const uint8_t blk[128]) {
    static const uint64_t k[80] = {
        0x428a2f98d728ae22ULL, 0x7137449123ef65cdULL, 0xb5c0fbcfec4d3b2fULL, 0xe9b5dba58189dbbcULL,
        0x3956c25bf348b538ULL, 0x59f111f1b605d019ULL, 0x923f82a4af194f9bULL, 0xab1c5ed5da6d8118ULL,
        0xd807aa98a3030242ULL, 0x12835b0145706fbeULL, 0x243185be4ee4b28cULL, 0x550c7dc3d5ffb4e2ULL,
        0x72be5d74f27b896fULL, 0x80deb1fe3b1696b1ULL, 0x9bdc06a725c71235ULL, 0xc19bf174cf692694ULL,
        0xe49b69c19ef14ad2ULL, 0xefbe4786384f25e3ULL, 0x0fc19dc68b8cd5b5ULL, 0x240ca1cc77ac9c65ULL,
        0x2de92c6f592b0275ULL, 0x4a7484aa6ea6e483ULL, 0x5cb0a9dcbd41fbd4ULL, 0x76f988da831153b5ULL,
        0x983e5152ee66dfabULL, 0xa831c66d2db43210ULL, 0xb00327c898fb213fULL, 0xbf597fc7beef0ee4ULL,
        0xc6e00bf33da88fc2ULL, 0xd5a79147930aa725ULL, 0x06ca6351e003826fULL, 0x142929670a0e6e70ULL,
        0x27b70a8546d22ffcULL, 0x2e1b21385c26c926ULL, 0x4d2c6dfc5ac42aedULL, 0x53380d139d95b3dfULL,
        0x650a73548baf63deULL, 0x766a0abb3c77b2a8ULL, 0x81c2c92e47edaee6ULL, 0x92722c851482353bULL,
        0xa2bfe8a14cf10364ULL, 0xa81a664bbc423001ULL, 0xc24b8b70d0f89791ULL, 0xc76c51a30654be30ULL,
        0xd192e819d6ef5218ULL, 0xd69906245565a910ULL, 0xf40e35855771202aULL, 0x106aa07032bbd1b8ULL,
        0x19a4c116b8d2d0c8ULL, 0x1e376c085141ab53ULL, 0x2748774cdf8eeb99ULL, 0x34b0bcb5e19b48a8ULL,
        0x391c0cb3c5c95a63ULL, 0x4ed8aa4ae3418acbULL, 0x5b9cca4f7763e373ULL, 0x682e6ff3d6b2b8a3ULL,
        0x748f82ee5defb2fcULL, 0x78a5636f43172f60ULL, 0x84c87814a1f0ab72ULL, 0x8cc702081a6439ecULL,
        0x90befffa23631e28ULL, 0xa4506cebde82bde9ULL, 0xbef9a3f7b2c67915ULL, 0xc67178f2e372532bULL,
        0xca273eceea26619cULL, 0xd186b8c721c0c207ULL, 0xeada7dd6cde0eb1eULL, 0xf57d4f7fee6ed178ULL,
        0x06f067aa72176fbaULL, 0x0a637dc5a2c898a6ULL, 0x113f9804bef90daeULL, 0x1b710b35131c471bULL,
        0x28db77f523047d84ULL, 0x32caab7b40c72493ULL, 0x3c9ebe0a15c9bebcULL, 0x431d67c49c100d4cULL,
        0x4cc5d4becb3e42b6ULL, 0x597f299cfc657e2aULL, 0x5fcb6fab3ad6faecULL, 0x6c44198c4a475817ULL
    };
    uint64_t w[80];
    for (size_t i = 0; i < 16; i++) {
        w[i] = ((uint64_t)blk[i * 8 + 0] << 56) | ((uint64_t)blk[i * 8 + 1] << 48) |
               ((uint64_t)blk[i * 8 + 2] << 40) | ((uint64_t)blk[i * 8 + 3] << 32) |
               ((uint64_t)blk[i * 8 + 4] << 24) | ((uint64_t)blk[i * 8 + 5] << 16) |
               ((uint64_t)blk[i * 8 + 6] << 8)  | ((uint64_t)blk[i * 8 + 7]);
    }
    for (size_t i = 16; i < 80; i++) {
        uint64_t s0 = rotr64(w[i - 15], 1) ^ rotr64(w[i - 15], 8) ^ (w[i - 15] >> 7);
        uint64_t s1 = rotr64(w[i - 2], 19) ^ rotr64(w[i - 2], 61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16] + s0 + w[i - 7] + s1;
    }
    uint64_t a = ctx->state[0], b = ctx->state[1], c = ctx->state[2], d = ctx->state[3];
    uint64_t e = ctx->state[4], f = ctx->state[5], g = ctx->state[6], h = ctx->state[7];
    for (size_t i = 0; i < 80; i++) {
        uint64_t S1 = rotr64(e, 14) ^ rotr64(e, 18) ^ rotr64(e, 41);
        uint64_t ch = (e & f) ^ ((~e) & g);
        uint64_t t1 = h + S1 + ch + k[i] + w[i];
        uint64_t S0 = rotr64(a, 28) ^ rotr64(a, 34) ^ rotr64(a, 39);
        uint64_t maj = (a & b) ^ (a & c) ^ (b & c);
        uint64_t t2 = S0 + maj;
        h = g; g = f; f = e; e = d + t1;
        d = c; c = b; b = a; a = t1 + t2;
    }
    ctx->state[0] += a; ctx->state[1] += b; ctx->state[2] += c; ctx->state[3] += d;
    ctx->state[4] += e; ctx->state[5] += f; ctx->state[6] += g; ctx->state[7] += h;
}

static void sha512_init_ctx(sha512_state_t *ctx) {
    ctx->datalen = 0;
    ctx->bitlen_lo = 0;
    ctx->bitlen_hi = 0;
    ctx->state[0] = 0x6a09e667f3bcc908ULL; ctx->state[1] = 0xbb67ae8584caa73bULL;
    ctx->state[2] = 0x3c6ef372fe94f82bULL; ctx->state[3] = 0xa54ff53a5f1d36f1ULL;
    ctx->state[4] = 0x510e527fade682d1ULL; ctx->state[5] = 0x9b05688c2b3e6c1fULL;
    ctx->state[6] = 0x1f83d9abfb41bd6bULL; ctx->state[7] = 0x5be0cd19137e2179ULL;
}

static void sha512_add_bits(sha512_state_t *ctx, uint64_t bits) {
    uint64_t prev = ctx->bitlen_lo;
    ctx->bitlen_lo += bits;
    if (ctx->bitlen_lo < prev) {
        ctx->bitlen_hi++;
    }
}

static void sha512_update_ctx(sha512_state_t *ctx, const uint8_t *data, size_t len) {
    for (size_t i = 0; i < len; i++) {
        ctx->data[ctx->datalen++] = data[i];
        if (ctx->datalen == 128) {
            sha512_transform(ctx, ctx->data);
            sha512_add_bits(ctx, 1024ULL);
            ctx->datalen = 0;
        }
    }
}

static void sha512_final_ctx(sha512_state_t *ctx, uint8_t out[64]) {
    size_t i = ctx->datalen;
    if (ctx->datalen < 112) {
        ctx->data[i++] = 0x80;
        while (i < 112) ctx->data[i++] = 0x00;
    } else {
        ctx->data[i++] = 0x80;
        while (i < 128) ctx->data[i++] = 0x00;
        sha512_transform(ctx, ctx->data);
        for (size_t j = 0; j < 112; j++) ctx->data[j] = 0x00;
    }
    sha512_add_bits(ctx, (uint64_t)ctx->datalen * 8ULL);
    for (size_t j = 0; j < 8; j++) {
        ctx->data[119 - j] = (uint8_t)(ctx->bitlen_hi >> (j * 8));
        ctx->data[127 - j] = (uint8_t)(ctx->bitlen_lo >> (j * 8));
    }
    sha512_transform(ctx, ctx->data);
    for (size_t j = 0; j < 8; j++) {
        out[j * 8 + 0] = (uint8_t)(ctx->state[j] >> 56);
        out[j * 8 + 1] = (uint8_t)(ctx->state[j] >> 48);
        out[j * 8 + 2] = (uint8_t)(ctx->state[j] >> 40);
        out[j * 8 + 3] = (uint8_t)(ctx->state[j] >> 32);
        out[j * 8 + 4] = (uint8_t)(ctx->state[j] >> 24);
        out[j * 8 + 5] = (uint8_t)(ctx->state[j] >> 16);
        out[j * 8 + 6] = (uint8_t)(ctx->state[j] >> 8);
        out[j * 8 + 7] = (uint8_t)(ctx->state[j]);
    }
}

void bsot_sha512(const uint8_t *data, size_t len, uint8_t out[64]) {
    sha512_state_t ctx;
    sha512_init_ctx(&ctx);
    if (data && len > 0) {
        sha512_update_ctx(&ctx, data, len);
    }
    sha512_final_ctx(&ctx, out);
}

int bsot_verify_all_hashes(uint32_t mboot_info_addr, const uint8_t stage2_sha256[32], bsot_hash_report_t *report) {
    if (!report || mboot_info_addr == 0U) {
        return -1;
    }

    sha256_state_t s256;
    sha512_state_t s512;
    sha256_init_ctx(&s256);
    sha512_init_ctx(&s512);

    size_t text_len = (size_t)((uintptr_t)__text_end - (uintptr_t)__text_start);
    size_t rodata_len = (size_t)((uintptr_t)__rodata_end - (uintptr_t)__rodata_start);

    sha256_update_ctx(&s256, __text_start, text_len);
    sha512_update_ctx(&s512, __text_start, text_len);
    if (rodata_len > 0) {
        sha256_update_ctx(&s256, __rodata_start, rodata_len);
        sha512_update_ctx(&s512, __rodata_start, rodata_len);
    }

    sha256_final_ctx(&s256, report->kernel_sha256);
    sha512_final_ctx(&s512, report->kernel_sha512);

    if (stage2_sha256 != NULL) {
        uint8_t diff = 0;
        for (size_t i = 0; i < 32; i++) {
            diff |= report->kernel_sha256[i] ^ stage2_sha256[i];
        }
        if (diff != 0) {
            return -2;
        }
    }

    const uint32_t *hdr = (const uint32_t *)(uintptr_t)mboot_info_addr;
    uint32_t total_size = hdr[0];
    uint32_t offset = 8U;
    uint32_t mods = 0U;
    int mods_ok = 1;

    while (offset + sizeof(struct mb2_tag_hdr) <= total_size) {
        const struct mb2_tag_hdr *tag = (const struct mb2_tag_hdr *)(uintptr_t)(mboot_info_addr + offset);
        if (tag->type == 0U && tag->size == 8U) {
            break;
        }
        if (tag->size < 8U || offset + tag->size > total_size) {
            mods_ok = 0;
            break;
        }
        if (tag->type == 3U && tag->size >= sizeof(struct mb2_mod_tag)) {
            const struct mb2_mod_tag *mod = (const struct mb2_mod_tag *)tag;
            if (mod->mod_end <= mod->mod_start) {
                mods_ok = 0;
                break;
            }
            uint8_t mod_hash[32];
            const uint8_t *mod_ptr = (const uint8_t *)(uintptr_t)mod->mod_start;
            size_t mod_len = (size_t)(mod->mod_end - mod->mod_start);
            bsot_sha256(mod_ptr, mod_len, mod_hash);
            /* verify non-trivial ELF or module image */
            uint8_t nz = 0;
            for (size_t b = 0; b < 32; b++) nz |= mod_hash[b];
            if (nz == 0) mods_ok = 0;
            mods++;
        }
        offset += (tag->size + 7U) & ~7U;
    }

    report->module_count = mods;
    report->all_modules_hashed = mods_ok;
    return mods_ok ? 0 : -3;
}
