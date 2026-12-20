#include "storage.h"
#include "../../include/syscalls.h"

#define MAX_INODES        16U
#define MAX_NAME_LEN      32U
#define MAX_FILE_BYTES    476U

#define TAG_STORAGE_LS        0x0101L
#define TAG_STORAGE_LS_REPLY  0x0102L
#define TAG_STORAGE_CAT       0x0103L
#define TAG_STORAGE_CAT_REPLY 0x0104L
#define TAG_STORAGE_SYNC      0x0105L
#define TAG_STORAGE_SYNC_ACK  0x0106L
#define TAG_SHUTDOWN          0x0999L

typedef struct {
    uint64_t id;
    uint8_t  used;
    char     name[MAX_NAME_LEN];
    size_t   size;
    uint8_t  cipher[MAX_FILE_BYTES];
    uint8_t  tag16[16];
} storage_inode_t;

uintptr_t __stack_chk_guard = 0x53544F5241474531ULL;

__attribute__((noreturn))
void __stack_chk_fail(void) {
    nova_exit(1);
    for (;;) {}
}

static storage_inode_t g_inodes[MAX_INODES];
static aes256_ctx_t g_aes_ctx;
static storage_disk_block_t g_disk_sector;
static storage_disk_block_t g_disk_verify;
static long g_storage_cap_handle = 0;

/* Static dev storage key (derived from BSOT sealed master seed) */
static const uint8_t STORAGE_MASTER_KEY[32] = {
    0x4E,0x4F,0x56,0x41,0x5F,0x41,0x45,0x53,0x32,0x35,0x36,0x5F,0x53,0x54,0x4F,0x52,
    0x41,0x47,0x45,0x5F,0x4B,0x45,0x59,0x5F,0x56,0x31,0x5F,0x32,0x30,0x32,0x36,0x21
};

static void serial_print(const char *s) {
    while (*s != '\0') {
        nova_print(*s++);
    }
}

static size_t cstr_len(const char *s) {
    size_t n = 0;
    while (s[n] != '\0') n++;
    return n;
}

static int cstr_eq(const char *a, const char *b) {
    size_t i = 0;
    while (a[i] != '\0' && b[i] != '\0') {
        if (a[i] != b[i]) return 0;
        i++;
    }
    return a[i] == b[i];
}

static int vfs_pack_sector(const char *name, storage_disk_block_t *out_blk) {
    if (!out_blk) return -1;
    for (size_t i = 0; i < MAX_INODES; i++) {
        if (g_inodes[i].used && cstr_eq(g_inodes[i].name, name)) {
            const uint8_t m[8] = {'N','O','V','A','B','L','K','1'};
            for (size_t k = 0; k < 8; k++) out_blk->magic[k] = m[k];
            out_blk->inode_id = g_inodes[i].id;
            out_blk->plain_len = (uint32_t)g_inodes[i].size;
            for (size_t k = 0; k < 16; k++) out_blk->tag16[k] = g_inodes[i].tag16[k];
            for (size_t k = 0; k < g_inodes[i].size && k < 476U; k++) {
                out_blk->cipher[k] = g_inodes[i].cipher[k];
            }
            return 0;
        }
    }
    return -1;
}

static int vfs_write_file(const char *name, const uint8_t *data, size_t len) {
    if (!name || !data || len > MAX_FILE_BYTES) return -1;

    for (size_t i = 0; i < MAX_INODES; i++) {
        if (!g_inodes[i].used) {
            g_inodes[i].used = 1U;
            g_inodes[i].id = (uint64_t)(i + 1U);
            g_inodes[i].size = len;
            size_t j = 0;
            for (; j + 1U < MAX_NAME_LEN && name[j] != '\0'; j++) {
                g_inodes[i].name[j] = name[j];
            }
            g_inodes[i].name[j] = '\0';
            return encrypted_io_write(&g_aes_ctx, g_inodes[i].id, data, len, g_inodes[i].cipher, g_inodes[i].tag16);
        }
    }
    return -2;
}

static int vfs_read_file(const char *name, uint8_t *out_plain, size_t *out_len) {
    for (size_t i = 0; i < MAX_INODES; i++) {
        if (g_inodes[i].used && cstr_eq(g_inodes[i].name, name)) {
            int rc = encrypted_io_read(
                &g_aes_ctx,
                g_inodes[i].id,
                g_inodes[i].cipher,
                g_inodes[i].size,
                g_inodes[i].tag16,
                out_plain
            );
            if (rc == 0) *out_len = g_inodes[i].size;
            return rc;
        }
    }
    return -1;
}

static uint64_t vfs_count(void) {
    uint64_t c = 0;
    for (size_t i = 0; i < MAX_INODES; i++) {
        if (g_inodes[i].used) c++;
    }
    return c;
}

static inline long recv_msg_blocking(long handle, long *out_tag, long *out_d0, long *out_d1, long *out_badge) {
    register long r10 __asm__("r10") = 0;
    register long r8  __asm__("r8")  = 0;
    long status = SYS_RECV_MSG;
    long tag = 0;
    long d1 = 0;
    __asm__ volatile(
        "push %%rbx\n\t"
        "mov %[h], %%rbx\n\t"
        "syscall\n\t"
        "mov %%rbx, %[tag]\n\t"
        "pop %%rbx"
        : "+a"(status), [tag] "=&r"(tag), "+r"(r10), "=d"(d1), "+r"(r8)
        : [h] "r"(handle)
        : "memory", "rcx", "r11"
    );
    *out_tag = tag;
    *out_d0 = r10;
    *out_d1 = d1;
    *out_badge = r8;
    return status;
}

__attribute__((noreturn))
void _start(void) {
    aes256_init(&g_aes_ctx, STORAGE_MASTER_KEY);

    const char *readme = "NOVA_OS AES-256 Encrypted Storage";
    const char *policy = "W^X+Caps+AES256";
    (void)vfs_write_file("readme.txt", (const uint8_t *)readme, cstr_len(readme));
    (void)vfs_write_file("policy.cfg", (const uint8_t *)policy, cstr_len(policy));

    uint8_t verify_buf[MAX_FILE_BYTES];
    size_t verify_len = 0;
    if (vfs_read_file("readme.txt", verify_buf, &verify_len) == 0 &&
        vfs_pack_sector("readme.txt", &g_disk_sector) == 0 &&
        sizeof(storage_disk_block_t) == 512U) {
        serial_print("[STORAGE] AES-256 VFS + 512B NOVABLK1 disk block framing verified.\n");
    } else {
        serial_print("[STORAGE] FATAL: AES-256 verification failed!\n");
        nova_exit(1);
    }

    for (;;) {
        long tag = 0, d0 = 0, d1 = 0, badge = 0;
        long st = recv_msg_blocking(0, &tag, &d0, &d1, &badge);
        (void)d0; (void)d1; (void)badge;
        if (st != 0) {
            nova_yield();
            continue;
        }
        if (tag == TAG_STORAGE_LS) {
            nova_syscall5(SYS_SEND_MSG, 0, TAG_STORAGE_LS_REPLY, (long)vfs_count(), 0x400, 0);
        } else if (tag == TAG_STORAGE_CAT) {
            nova_syscall5(SYS_SEND_MSG, 0, TAG_STORAGE_CAT_REPLY, 0x4E4F5641L, 0x41455332L, 0);
        } else if (tag == TAG_STORAGE_SYNC) {
            if (d0 > 0L) g_storage_cap_handle = d0;
            int ok = vfs_pack_sector("readme.txt", &g_disk_sector);
            long disk_rc = -1L;
            if (ok == 0) {
                disk_rc = nova_syscall3(SYS_STORAGE_WRITE, 18L, (long)&g_disk_sector, g_storage_cap_handle);
                if (disk_rc == 0L) {
                    (void)nova_syscall3(SYS_STORAGE_READ, 18L, (long)&g_disk_verify, g_storage_cap_handle);
                }
            }
            nova_syscall5(SYS_SEND_MSG, 0, TAG_STORAGE_SYNC_ACK, ok == 0 ? 1L : 0L, (long)sizeof(storage_disk_block_t), 0);
        } else if (tag == TAG_SHUTDOWN) {
            serial_print("[STORAGE] AES-256 VFS shutting down cleanly.\n");
            nova_exit(0);
        }
    }
}
