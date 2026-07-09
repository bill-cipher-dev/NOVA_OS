; NOVA_OS - boot/entry.asm (Phase 2: الانتقال إلى Long Mode)
;
; يبدأ التنفيذ هنا مباشرة بعد أن يسلّم GRUB التحكم في Protected Mode (32-بت).
; هذا الملف مسؤول عن:
;   1) التحقق من صحة الإقلاع: Multiboot2 magic, توفر CPUID, دعم Long Mode فعليًا
;   2) بناء جداول صفحات أولية (Identity Mapping لأول 1GB عبر صفحات ضخمة 2MB)
;   3) الانتقال الفعلي إلى Long Mode (64-بت): PAE -> EFER.LME -> CR0.PG -> far jump
;   4) استدعاء kernel_main المكتوبة الآن بلغة Rust 64-بت حقيقية
;
; بناء جداول الصفحات هنا مؤقت ومبسّط (Identity map ثابت لأول 1GB فقط).
; في المرحلة 3 سينتقل هذا المنطق فعليًا إلى core/src/ (مدير ذاكرة حقيقي
; قابل للتوسع)، لكننا نبنيه هنا أولًا كأساس مُختبر قبل تفكيكه.

section .multiboot2_header
align 8
mb2_header_start:
    dd 0xE85250D6                                    ; magic الخاص بـ Multiboot2
    dd 0                                             ; architecture: i386 protected mode
    dd mb2_header_end - mb2_header_start
    dd -(0xE85250D6 + 0 + (mb2_header_end - mb2_header_start))

    align 8
    dw 0
    dw 0
    dd 8
mb2_header_end:

section .bss
align 4096
p4_table:
    resb 4096
p3_table:
    resb 4096
p2_table:
    resb 4096

align 16
stack_bottom:
    resb 64 * 1024                                   ; 64KB مبدئيًا (سيُستبدل بمكدس محمي بـ Guard Pages لاحقًا)
stack_top:

; حفظ magic number وعنوان بنية Multiboot2 عبر مراحل الانتقال لـ 64-بت
saved_magic:
    resd 1
saved_mboot_addr:
    resd 1

section .rodata
gdt64:
    dq 0                                             ; Null descriptor (إلزامي)
.code: equ $ - gdt64
    dq (1<<43) | (1<<44) | (1<<47) | (1<<53)         ; Code: Executable, S=1, Present, Long-mode(L)
.pointer:
    dw $ - gdt64 - 1
    dq gdt64

CODE_SEG equ gdt64.code

section .text
bits 32
global _start
extern kernel_main

_start:
    mov esp, stack_top
    mov ebp, esp

    mov [saved_magic], eax
    mov [saved_mboot_addr], ebx

    call check_multiboot
    call check_cpuid
    call check_long_mode

    call set_up_page_tables
    call enable_paging

    lgdt [gdt64.pointer]
    jmp CODE_SEG:long_mode_start

.hang32:
    hlt
    jmp .hang32

; ----------------------------------------------------------------------------
; فحوصات ما قبل الانتقال - أي فشل هنا يطبع رمز خطأ على VGA ويوقف المعالج،
; لأننا لسنا بعد في Long Mode ولا تتوفر لدينا أي طريقة تشخيص أخرى في هذه اللحظة.
; ----------------------------------------------------------------------------

check_multiboot:
    cmp dword [saved_magic], 0x36d76289
    jne .no_multiboot
    ret
.no_multiboot:
    mov al, "0"
    jmp error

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
    jmp error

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
    jmp error

; ----------------------------------------------------------------------------
; بناء جداول الصفحات: P4[0] -> P3[0] -> P2[0..511] كصفحات ضخمة 2MB
; النتيجة: أول 1GB من الذاكرة الفيزيائية مُطابق (Identity Mapped) في الذاكرة
; الافتراضية، وهو كافٍ لتشغيل النواة والوصول لذاكرة VGA/Serial في هذه المرحلة.
; ----------------------------------------------------------------------------

set_up_page_tables:
    mov eax, p3_table
    or eax, 0b11              ; present + writable
    mov [p4_table], eax

    mov eax, p2_table
    or eax, 0b11
    mov [p3_table], eax

    mov ecx, 0
.map_p2_table:
    mov eax, 0x200000         ; حجم الصفحة الضخمة: 2MB
    mul ecx
    or eax, 0b10000011        ; present + writable + huge page
    mov [p2_table + ecx * 8], eax

    inc ecx
    cmp ecx, 512
    jne .map_p2_table

    ret

enable_paging:
    mov eax, p4_table
    mov cr3, eax               ; تحميل عنوان P4 في CR3

    mov eax, cr4
    or eax, 1 << 5              ; تفعيل PAE
    mov cr4, eax

    mov ecx, 0xC0000080         ; EFER MSR
    rdmsr
    or eax, 1 << 8               ; تفعيل بت Long Mode Enable
    wrmsr

    mov eax, cr0
    or eax, 1 << 31              ; تفعيل Paging
    mov cr0, eax

    ret

; يطبع "ERR: X" مباشرة على ذاكرة VGA النصية (0xb8000) ثم يوقف المعالج نهائيًا
error:
    mov dword [0xb8000], 0x4f524f45   ; "ER" بخلفية حمراء
    mov dword [0xb8004], 0x4f3a4f52   ; "R:"
    mov dword [0xb8008], 0x4f204f20   ; "  "
    mov byte  [0xb800a], al
    hlt
    jmp $

; ----------------------------------------------------------------------------
; من هنا فصاعدًا المعالج فعليًا في Long Mode (64-بت)
; ----------------------------------------------------------------------------
bits 64
long_mode_start:
    ; في Long Mode الأساس/الحد غير مستخدمين فعليًا لمسجلات القطاعات؛ نصفّرها
    mov ax, 0
    mov ss, ax
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax

    ; System V AMD64 ABI: أول وسيطين صحيحين يُمرَّران عبر rdi, rsi
    mov edi, [saved_magic]
    mov esi, [saved_mboot_addr]
    call kernel_main

.hang64:
    hlt
    jmp .hang64
