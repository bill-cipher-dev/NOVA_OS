/* NOVA_OS - linker.ld
 * خريطة الذاكرة الأولية للنواة.
 * النواة تُحمَّل عند 1MB (المنطقة القياسية بعد BIOS/GRUB) وتفصل الأقسام
 * بحيث تُعرف حدود .rodata/.data/.bss بوضوح لتُستخدم لاحقًا من bsot/paging_init
 * عند فرض حماية NX/RO على كل قسم.
 */

ENTRY(_start)

SECTIONS {
    . = 1M;

    __kernel_start = .;

    .multiboot2_header : {
        KEEP(*(.multiboot2_header))
    }

    .text : {
        *(.text .text.*)
    }

    .rodata : {
        *(.rodata .rodata.*)
    }

    .data : {
        *(.data .data.*)
    }

    .bss : {
        *(COMMON)
        *(.bss .bss.*)
    }

    __kernel_end = .;

    /DISCARD/ : {
        *(.comment)
        *(.eh_frame)
        *(.note .note.*)
    }
}
