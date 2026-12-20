/* NOVA_OS - boot/x86_64/paging_init.c
 *
 * إعداد جداول الصفحات ذات المستويات الأربعة (4-Level Paging) على معمارية x86_64
 * وفرض العزل الأمني قبل تسليم التحكم إلى kernel_main:
 *   - حراسة الصفحة الصفرية (Null Guard Page at 0x0000)
 *   - فرض سياسة W^X على مستوى الصفحات (4KB):
 *       .text         -> R + X (غير قابلة للكتابة، Supervisor-only)
 *       .rodata       -> R + NX (غير قابلة للكتابة أو التنفيذ، Supervisor-only)
 *       .data / .bss  -> R + W + NX (غير قابلة للتنفيذ، Supervisor-only)
 *       .bsot         -> R + W + NX (معزولة عن Ring 3)
 *       .ai_reserved  -> R + W + NX (ذاكرة AI معزولة تماماً عن Ring 3)
 *       .recovery_vault -> R + W + NX (معزولة عن Ring 3)
 *   - تفعيل CR0.WP (Write Protect) لفرض حماية القراءة فقط حتى في Ring 0
 *   - التحقق من تفعيل EFER.NXE
 */

#include <stdint.h>
#include <stddef.h>

#define PAGE_SIZE_4K        4096ULL
#define PAGE_SIZE_2M        (2ULL * 1024ULL * 1024ULL)
#define ENTRY_COUNT         512U
#define FINE_P1_TABLES      32U   /* 32 * 2MB = 64MB fine-grained 4KB page coverage */
#define FINE_LIMIT_BYTES    ((uint64_t)FINE_P1_TABLES * PAGE_SIZE_2M)

#define PTE_PRESENT         (1ULL << 0)
#define PTE_WRITABLE        (1ULL << 1)
#define PTE_USER            (1ULL << 2)
#define PTE_HUGE            (1ULL << 7)
#define PTE_NX              (1ULL << 63)
#define PTE_ADDR_MASK       0x000FFFFFFFFFF000ULL

#define IA32_EFER_MSR       0xC0000080U
#define EFER_NXE_BIT        (1ULL << 11)
#define CR0_WP_BIT          (1ULL << 16)

/* رموز الحدود المصدّرة من boot/linker.ld */
extern uint8_t __kernel_start[];
extern uint8_t __text_start[];
extern uint8_t __text_end[];
extern uint8_t __rodata_start[];
extern uint8_t __rodata_end[];
extern uint8_t __data_start[];
extern uint8_t __data_end[];
extern uint8_t __bss_start[];
extern uint8_t __bss_end[];
extern uint8_t __bsot_start[];
extern uint8_t __bsot_end[];
extern uint8_t __ai_reserved_start[];
extern uint8_t __ai_reserved_end[];
extern uint8_t __recovery_start[];
extern uint8_t __recovery_end[];
extern uint8_t __kernel_end[];

/* جداول الصفحات النهائية للنواة محاذاة على 4KB في قسم .bss */
__attribute__((aligned(4096))) static uint64_t nova_p4[ENTRY_COUNT];
__attribute__((aligned(4096))) static uint64_t nova_p3[ENTRY_COUNT];
__attribute__((aligned(4096))) static uint64_t nova_p2[4][ENTRY_COUNT];
__attribute__((aligned(4096))) static uint64_t nova_p1[FINE_P1_TABLES][ENTRY_COUNT];

static inline uint64_t read_cr0(void) {
    uint64_t val;
    __asm__ volatile("mov %%cr0, %0" : "=r"(val));
    return val;
}

static inline void write_cr0(uint64_t val) {
    __asm__ volatile("mov %0, %%cr0" : : "r"(val) : "memory");
}

static inline void write_cr3(uint64_t phys) {
    __asm__ volatile("mov %0, %%cr3" : : "r"(phys) : "memory");
}

static inline uint64_t read_efer(void) {
    uint32_t low, high;
    __asm__ volatile("rdmsr" : "=a"(low), "=d"(high) : "c"(IA32_EFER_MSR));
    return ((uint64_t)high << 32) | (uint64_t)low;
}

static inline void write_efer(uint64_t val) {
    uint32_t low = (uint32_t)val;
    uint32_t high = (uint32_t)(val >> 32);
    __asm__ volatile("wrmsr" : : "c"(IA32_EFER_MSR), "a"(low), "d"(high) : "memory");
}

static void zero_table(uint64_t *tbl, size_t count) {
    for (size_t i = 0; i < count; i++) {
        tbl[i] = 0ULL;
    }
}

static uint64_t classify_low_page_flags(uint64_t addr) {
    uint64_t text_s  = (uint64_t)(uintptr_t)__text_start;
    uint64_t text_e  = (uint64_t)(uintptr_t)__text_end;
    uint64_t ro_s    = (uint64_t)(uintptr_t)__rodata_start;
    uint64_t ro_e    = (uint64_t)(uintptr_t)__rodata_end;
    uint64_t data_s  = (uint64_t)(uintptr_t)__data_start;
    uint64_t kern_e  = (uint64_t)(uintptr_t)__kernel_end;

    /* 1. Null Guard Page (0x0000): غير مُعيَّنة إطلاقاً لكشف أي Null Dereference */
    if (addr == 0ULL) {
        return 0ULL;
    }

    /* 1b. صفحة SMP AP Trampoline (0x8000): مطلوبة لتشغيل النواة الثانوية AP عند الإقلاع */
    if (addr == 0x8000ULL) {
        return PTE_PRESENT | PTE_WRITABLE;
    }

    /* 2. قسم الكود (.multiboot2_header + .text): R + X فقط (لا كتابة، لا Ring 3) */
    if (addr >= text_s && addr < text_e) {
        return PTE_PRESENT;
    }

    /* 3. قسم الثوابت (.rodata): R + NX فقط (لا كتابة، لا تنفيذ، لا Ring 3) */
    if (addr >= ro_s && addr < ro_e) {
        return PTE_PRESENT | PTE_NX;
    }

    /* 4. بيانات النواة + BSOT + AI Reserved + Recovery Vault: R + W + NX (Supervisor-only) */
    if (addr >= data_s && addr < kern_e) {
        return PTE_PRESENT | PTE_WRITABLE | PTE_NX;
    }

    /* 5. بقية الذاكرة المنخفضة / الإطارات الحرة: R + W + NX (Supervisor-only) */
    return PTE_PRESENT | PTE_WRITABLE | PTE_NX;
}

static uint64_t lookup_pte(uint64_t virt) {
    uint64_t i4 = (virt >> 39) & 0x1FFULL;
    uint64_t i3 = (virt >> 30) & 0x1FFULL;
    uint64_t i2 = (virt >> 21) & 0x1FFULL;
    uint64_t i1 = (virt >> 12) & 0x1FFULL;

    if ((nova_p4[i4] & PTE_PRESENT) == 0) return 0;
    uint64_t *p3 = (uint64_t *)(uintptr_t)(nova_p4[i4] & PTE_ADDR_MASK);

    if ((p3[i3] & PTE_PRESENT) == 0) return 0;
    uint64_t *p2 = (uint64_t *)(uintptr_t)(p3[i3] & PTE_ADDR_MASK);

    if ((p2[i2] & PTE_PRESENT) == 0) return 0;
    if ((p2[i2] & PTE_HUGE) != 0) return p2[i2];

    uint64_t *p1 = (uint64_t *)(uintptr_t)(p2[i2] & PTE_ADDR_MASK);
    return p1[i1];
}

int paging_init(void) {
    uint64_t kern_end = (uint64_t)(uintptr_t)__kernel_end;
    if (kern_end > FINE_LIMIT_BYTES) {
        return -1;
    }

    /* تصفير الجداول العليا */
    zero_table(nova_p4, ENTRY_COUNT);
    zero_table(nova_p3, ENTRY_COUNT);

    /* ربط P4[0] -> nova_p3 (Supervisor + Writable في الجداول الوسيطة،
     * والمنع الفعلي يُفرض على مستوى P1/P2 وباقي P4[1..511] غير موجودة).
     * ملاحظة: يُبقى على PTE_USER في المستويات الوسيطة P4[0]/P3/P2 غير مفعل
     * لأن عمليات Ring 3 تُعيَّن في مداخل P4[224..230] المستقلة. */
    nova_p4[0] = ((uint64_t)(uintptr_t)nova_p3 & PTE_ADDR_MASK) | PTE_PRESENT | PTE_WRITABLE;

    for (uint32_t g = 0; g < 4; g++) {
        zero_table(nova_p2[g], ENTRY_COUNT);
        nova_p3[g] = ((uint64_t)(uintptr_t)nova_p2[g] & PTE_ADDR_MASK) | PTE_PRESENT | PTE_WRITABLE;

        for (uint32_t i = 0; i < ENTRY_COUNT; i++) {
            uint64_t phys_2m = ((uint64_t)g * ENTRY_COUNT + (uint64_t)i) * PAGE_SIZE_2M;
            if (g == 0 && i < FINE_P1_TABLES) {
                /* تعيين تفصيلي بدقة 4KB لأول 32MB (النواة + BSOT + AI + Recovery) */
                for (uint32_t p = 0; p < ENTRY_COUNT; p++) {
                    uint64_t phys_4k = phys_2m + (uint64_t)p * PAGE_SIZE_4K;
                    uint64_t flags = classify_low_page_flags(phys_4k);
                    nova_p1[i][p] = (flags == 0ULL) ? 0ULL : ((phys_4k & PTE_ADDR_MASK) | flags);
                }
                nova_p2[g][i] = ((uint64_t)(uintptr_t)nova_p1[i] & PTE_ADDR_MASK) | PTE_PRESENT | PTE_WRITABLE;
            } else {
                /* صفحات ضخمة 2MB من 32MB حتى 4GB (MMIO / Framebuffer / APIC): لا تنفيذ (NX) ولا Ring 3 */
                nova_p2[g][i] = (phys_2m & PTE_ADDR_MASK) | PTE_PRESENT | PTE_WRITABLE | PTE_HUGE | PTE_NX;
            }
        }
    }

    /* ضمان تفعيل EFER.NXE (البت 11) قبل تحميل CR3 الجديد */
    uint64_t efer = read_efer();
    if ((efer & EFER_NXE_BIT) == 0) {
        write_efer(efer | EFER_NXE_BIT);
    }

    /* فرض CR0.WP (البت 16) لمنع الكتابة في .text و .rodata حتى من Ring 0 */
    uint64_t cr0 = read_cr0();
    if ((cr0 & CR0_WP_BIT) == 0) {
        write_cr0(cr0 | CR0_WP_BIT);
    }

    /* تفعيل جداول الصفحات المعزولة وتفريغ TLB */
    write_cr3((uint64_t)(uintptr_t)nova_p4 & PTE_ADDR_MASK);
    return 0;
}

int paging_verify_isolation(void) {
    /* 1. التحقق من أن الصفحة الصفرية (0x0) محمية وغير معيّنة */
    if ((lookup_pte(0x0ULL) & PTE_PRESENT) != 0) {
        return -1;
    }

    /* 2. التحقق من أن .text غير قابلة للكتابة وقابلة للتنفيذ و Supervisor-only */
    uint64_t text_pte = lookup_pte((uint64_t)(uintptr_t)__text_start);
    if ((text_pte & PTE_PRESENT) == 0 ||
        (text_pte & PTE_WRITABLE) != 0 ||
        (text_pte & PTE_NX) != 0 ||
        (text_pte & PTE_USER) != 0) {
        return -2;
    }

    /* 3. التحقق من أن .rodata للقراءة فقط وغير قابلة للتنفيذ (W=0, NX=1, U=0) */
    uint64_t ro_s = (uint64_t)(uintptr_t)__rodata_start;
    uint64_t ro_e = (uint64_t)(uintptr_t)__rodata_end;
    if (ro_s < ro_e) {
        uint64_t ro_pte = lookup_pte(ro_s);
        if ((ro_pte & PTE_PRESENT) == 0 ||
            (ro_pte & PTE_WRITABLE) != 0 ||
            (ro_pte & PTE_NX) == 0 ||
            (ro_pte & PTE_USER) != 0) {
            return -3;
        }
    }

    /* 4. التحقق من عزل ذاكرة الذكاء الاصطناعي (.ai_reserved) و BSOT و Recovery عن المستخدم والتنفيذ */
    uint64_t ai_pte = lookup_pte((uint64_t)(uintptr_t)__ai_reserved_start);
    if ((ai_pte & PTE_PRESENT) == 0 ||
        (ai_pte & PTE_NX) == 0 ||
        (ai_pte & PTE_USER) != 0) {
        return -4;
    }

    uint64_t rec_pte = lookup_pte((uint64_t)(uintptr_t)__recovery_start);
    if ((rec_pte & PTE_PRESENT) == 0 ||
        (rec_pte & PTE_NX) == 0 ||
        (rec_pte & PTE_USER) != 0) {
        return -5;
    }

    uint64_t bsot_s = (uint64_t)(uintptr_t)__bsot_start;
    uint64_t bsot_e = (uint64_t)(uintptr_t)__bsot_end;
    if (bsot_s < bsot_e) {
        uint64_t bsot_pte = lookup_pte(bsot_s);
        if ((bsot_pte & PTE_PRESENT) == 0 ||
            (bsot_pte & PTE_NX) == 0 ||
            (bsot_pte & PTE_USER) != 0) {
            return -6;
        }
    }

    /* 5. التحقق من تفعيل CR0.WP و EFER.NXE عتادياً */
    if ((read_cr0() & CR0_WP_BIT) == 0) {
        return -7;
    }
    if ((read_efer() & EFER_NXE_BIT) == 0) {
        return -8;
    }

    return 0;
}
