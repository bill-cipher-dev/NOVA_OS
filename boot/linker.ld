/* NOVA_OS - boot/linker.ld
 * خريطة الذاكرة الموحّدة للنواة ومناطق الأمان (Kernel / BSOT / AI / Recovery).
 * تُحمَّل النواة عند 1MB (0x00100000) وتُحاذى كل منطقة على حدود صفحة 4KB
 * لتمكين paging_init.c من فرض صلاحيات W^X (RX / RO+NX / RW+NX) والعزل الصارم.
 */

ENTRY(_start)

SECTIONS {
    . = 1M;

    __kernel_start = .;

    /* بداية منطقة الكود القابلة للتنفيذ فقط (R + X, W = 0) */
    __text_start = .;

    .multiboot2_header ALIGN(8) : {
        KEEP(*(.multiboot2_header))
    }

    .text ALIGN(64) : {
        *(.text .text.*)
    }

    . = ALIGN(4096);
    __text_end = .;

    /* بيانات ثابتة للقراءة فقط وغير قابلة للتنفيذ (R, W = 0, NX = 1) */
    __rodata_start = .;
    .rodata ALIGN(4096) : {
        *(.rodata .rodata.*)
    }
    . = ALIGN(4096);
    __rodata_end = .;

    /* بيانات قابلة للكتابة وغير قابلة للتنفيذ (R + W, NX = 1) */
    __data_start = .;
    .data ALIGN(4096) : {
        *(.data .data.*)
    }
    . = ALIGN(4096);
    __data_end = .;

    __bss_start = .;
    .bss ALIGN(4096) : {
        *(COMMON)
        *(.bss .bss.*)
    }
    . = ALIGN(4096);
    __bss_end = .;

    /* منطقة سلسلة الإقلاع الموثوقة BSOT (معزولة Supervisor-only, NX) */
    __bsot_start = .;
    .bsot ALIGN(4096) (NOLOAD) : {
        *(.bsot .bsot.*)
        . += 4K;
        . = ALIGN(4096);
    }
    __bsot_end = .;

    /* منطقة ذاكرة الذكاء الاصطناعي المحجوزة المعزولة تماماً عن Ring 3 */
    __ai_reserved_start = .;
    .ai_reserved ALIGN(4096) (NOLOAD) : {
        *(.ai_reserved .ai_reserved.*)
        . += 64K;
        . = ALIGN(4096);
    }
    __ai_reserved_end = .;

    /* منطقة مخزن الاسترداد (Recovery Vault) */
    __recovery_start = .;
    .recovery_vault ALIGN(4096) (NOLOAD) : {
        *(.recovery_vault .recovery_vault.*)
        . += 16K;
        . = ALIGN(4096);
    }
    __recovery_end = .;

    . = ALIGN(4096);
    __kernel_end = .;

    /DISCARD/ : {
        *(.comment)
        *(.eh_frame)
        *(.eh_frame_hdr)
        *(.note .note.*)
    }
}
