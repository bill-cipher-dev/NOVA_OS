; NOVA_OS - boot/x86_64/entry.asm
;
; نقطة الدخول الأولى للنواة (Multiboot2 -> Protected Mode 32-bit -> Long Mode 64-bit).
; المسؤوليات:
;   1) توفير ترويسة Multiboot2 مع طلب وضع رسومي VESA 800x600x32 لـ GRUB.
;   2) التحقق من صحة magic number الخاص بـ Multiboot2، ودعم CPUID، ودعم Long Mode.
;   3) تهيئة جداول صفحات تمهيدية (Identity Map لأول 4GB) وتفعيل PAE + EFER.LME + EFER.NXE + Paging.
;   4) إعداد Stack أولي والانتقال إلى 64-bit Long Mode ثم استدعاء boot_stage2_main (في stage2.c).

section .multiboot2_header
align 8
mb2_header_start:
    dd 0xE85250D6                                    ; Multiboot2 magic
    dd 0                                             ; Architecture: x86 protected mode
    dd mb2_header_end - mb2_header_start             ; Header length
    dd -(0xE85250D6 + 0 + (mb2_header_end - mb2_header_start)) ; Checksum

    ; طلب تهيئة VESA Framebuffer (800x600x32)
    align 8
    dw 5                                             ; type = 5 (MULTIBOOT_HEADER_TAG_FRAMEBUFFER)
    dw 1                                             ; flags = 1 (optional)
    dd 20                                            ; size = 20 bytes
    dd 800                                           ; width
    dd 600                                           ; height
    dd 32                                            ; depth = 32 bpp

    align 8
    dw 0                                             ; type = 0 (END)
    dw 0                                             ; flags = 0
    dd 8                                             ; size = 8
mb2_header_end:

section .bss
align 4096
bootstrap_p4_table:
    resb 4096
bootstrap_p3_table:
    resb 4096
bootstrap_p2_table:
    resb 4096 * 4                                    ; 4 جداول P2 = 4GB identity map تمهيدي

align 16
stack_bottom:
    resb 512 * 1024                                  ; 512KB Kernel Initial Stack
stack_top:

saved_magic:
    resd 1
saved_mboot_addr:
    resd 1

section .rodata
gdt64:
    dq 0                                             ; Null descriptor
.code: equ $ - gdt64
    dq (1<<43) | (1<<44) | (1<<47) | (1<<53)         ; 64-bit Kernel Code Segment
.pointer:
    dw $ - gdt64 - 1
    dq gdt64

CODE_SEG equ gdt64.code

section .text
bits 32
global _start
extern boot_stage2_main

_start:
    cli
    mov esp, stack_top
    mov ebp, esp

    mov [saved_magic], eax
    mov [saved_mboot_addr], ebx

    call check_multiboot
    call check_cpuid
    call check_long_mode

    call setup_bootstrap_paging
    call enable_long_mode

    lgdt [gdt64.pointer]
    jmp CODE_SEG:long_mode_start

.hang32:
    hlt
    jmp .hang32

check_multiboot:
    cmp dword [saved_magic], 0x36d76289
    jne .no_multiboot
    ret
.no_multiboot:
    mov al, "0"
    jmp boot_error

check_cpuid:
    pushfd
    pop eax
    mov ecx, eax
    xor eax, 1 << 21
    push eax
    popfd
    pushfd
    pop eax
    push ecx
    popfd
    cmp eax, ecx
    je .no_cpuid
    ret
.no_cpuid:
    mov al, "1"
    jmp boot_error

check_long_mode:
    mov eax, 0x80000000
    cpuid
    cmp eax, 0x80000001
    jb .no_long_mode

    mov eax, 0x80000001
    cpuid
    test edx, 1 << 29
    jz .no_long_mode
    ret
.no_long_mode:
    mov al, "2"
    jmp boot_error

setup_bootstrap_paging:
    mov eax, bootstrap_p3_table
    or eax, 0b11                                     ; Present + Writable
    mov [bootstrap_p4_table], eax

    mov eax, bootstrap_p2_table
    or eax, 0b11
    mov [bootstrap_p3_table], eax
    add eax, 4096
    mov [bootstrap_p3_table + 8], eax
    add eax, 4096
    mov [bootstrap_p3_table + 16], eax
    add eax, 4096
    mov [bootstrap_p3_table + 24], eax

    mov ecx, 0
.map_p2:
    mov eax, 0x200000                                ; 2MB huge page
    mul ecx
    or eax, 0b10000011                               ; Present + Writable + Huge
    mov [bootstrap_p2_table + ecx * 8], eax
    inc ecx
    cmp ecx, 2048                                    ; 2048 * 2MB = 4GB
    jne .map_p2
    ret

enable_long_mode:
    mov eax, bootstrap_p4_table
    mov cr3, eax

    mov eax, cr4
    or eax, (1 << 5) | (1 << 9) | (1 << 10)          ; PAE + OSFXSR + OSXMMEXCPT
    mov cr4, eax

    mov ecx, 0xC0000080                              ; IA32_EFER
    rdmsr
    or eax, (1 << 8) | (1 << 11)                     ; LME + NXE
    wrmsr

    mov eax, cr0
    and eax, ~(1 << 2)                               ; Clear EM
    or eax, (1 << 1) | (1 << 31)                     ; Set MP + PG
    mov cr0, eax
    ret

boot_error:
    mov dword [0xb8000], 0x4f524f45                  ; "ER"
    mov dword [0xb8004], 0x4f3a4f52                  ; "R:"
    mov dword [0xb8008], 0x4f204f20                  ; "  "
    mov byte  [0xb800a], al
    hlt
    jmp $

bits 64
default rel
long_mode_start:
    mov ax, 0
    mov ss, ax
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax

    ; System V AMD64 ABI: rdi = magic, rsi = mboot_info_addr
    mov edi, [saved_magic]
    mov esi, [saved_mboot_addr]
    call boot_stage2_main

.hang64:
    hlt
    jmp .hang64
