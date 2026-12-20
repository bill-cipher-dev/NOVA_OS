#ifndef NOVA_STORAGE_H
#define NOVA_STORAGE_H

#include <stdint.h>
#include <stddef.h>

#define AES256_KEY_BYTES   32U
#define AES256_BLOCK_BYTES 16U
#define AES256_NR          14U
#define AES256_ROUND_WORDS 60U

typedef struct {
    uint32_t rk[AES256_ROUND_WORDS];
} aes256_ctx_t;

void aes256_init(aes256_ctx_t *ctx, const uint8_t key[AES256_KEY_BYTES]);
void aes256_encrypt_block(const aes256_ctx_t *ctx, const uint8_t in[16], uint8_t out[16]);
void aes256_decrypt_block(const aes256_ctx_t *ctx, const uint8_t in[16], uint8_t out[16]);

void aes256_ctr_crypt(
    const aes256_ctx_t *ctx,
    const uint8_t nonce12[12],
    uint32_t counter_start,
    const uint8_t *in,
    uint8_t *out,
    size_t len
);

int encrypted_io_write(
    const aes256_ctx_t *ctx,
    uint64_t inode_id,
    const uint8_t *plain,
    size_t len,
    uint8_t *cipher_out,
    uint8_t tag16_out[16]
);

int encrypted_io_read(
    const aes256_ctx_t *ctx,
    uint64_t inode_id,
    const uint8_t *cipher,
    size_t len,
    const uint8_t expected_tag16[16],
    uint8_t *plain_out
);

typedef struct __attribute__((packed)) {
    uint8_t  magic[8];     /* "NOVABLK1" */
    uint64_t inode_id;
    uint32_t plain_len;
    uint8_t  tag16[16];
    uint8_t  cipher[476];
} storage_disk_block_t;

#endif
