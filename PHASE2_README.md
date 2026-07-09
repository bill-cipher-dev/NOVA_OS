# NOVA_OS — المرحلة 2: الانتقال الفعلي إلى Long Mode (x86_64)

## ماذا تغيّر عن المرحلة 1

| الملف | التغيير |
|---|---|
| `boot/entry.asm` | أعيدت كتابته بالكامل: فحوصات (multiboot/cpuid/long mode) + بناء جداول صفحات Identity Mapping لأول 1GB + تفعيل PAE/LME/Paging + far jump حقيقي إلى 64-بت |
| `core/x86_64-nova.json` | هدف بناء 64-بت جديد (بدل i686 المؤقت في المرحلة 1) |
| `core/build.rs` | يجمّع entry.asm الآن بصيغة `elf64` بدل `elf32` |
| `core/.cargo/config.toml` | target صار `x86_64-nova.json` |
| `scripts/build_iso.sh` | يبني بهدف x86_64 |
| `scripts/run_qemu.sh` | يشغّل عبر `qemu-system-x86_64` بدل `qemu-system-i386` |
| `core/src/main.rs` | رسالة نجاح جديدة + طباعة `sizeof(usize)` كإثبات ملموس أننا فعليًا في 64-بت (يجب أن تظهر 8) |

`core/src/vga.rs` و `core/src/serial.rs` لم يتغيرا — inline assembly للمنافذ (`in`/`out`) يعمل بنفس الشكل في 64-بت.

## آلية الانتقال (باختصار تقني)

1. GRUB يسلّم التحكم في Protected Mode (32-بت) كالمعتاد.
2. `check_multiboot` / `check_cpuid` / `check_long_mode`: يفشل الإقلاع بأمان (رسالة خطأ على الشاشة) لو أي شرط ناقص، بدل تعليق صامت.
3. `set_up_page_tables`: يبني P4 → P3 → P2[0..511] بصفحات ضخمة 2MB، أي Identity Mapping لأول 1GB.
4. `enable_paging`: PAE في CR4 → LME في EFER MSR → Paging في CR0.
5. `lgdt` + `jmp CODE_SEG:long_mode_start`: قفزة بعيدة تُفعّل 64-بت فعليًا (وليس مجرد تصريح).
6. من `long_mode_start` فصاعدًا الكود بأكمله (`bits 64`) ينادي `kernel_main` المُصرَّفة الآن كنواة x86_64 حقيقية.

## كيف تبنيه وتشغّله (نفس الخطوات، نفس الأدوات)

لا حاجة لتثبيت أي شيء إضافي — الأدوات نفسها من المرحلة 1 تكفي:

```bash
cd NOVA_OS
./scripts/build_iso.sh
./scripts/run_qemu.sh
```

**النتيجة المتوقعة على الشاشة:**
```
NOVA_OS microkernel -- Phase 2 boot successful.
Long Mode (x86_64) active. Multiboot2 handoff verified.
```

**وفي الطرفية (سجلات Serial):**
```
[NOVA_OS] BSOT handoff received.
[NOVA_OS] Kernel initialized in 64-bit Long Mode.
[NOVA_OS] sizeof(usize) = 8 (confirmed 64-bit)
[NOVA_OS] mboot_info @ 0x...
[NOVA_OS] Entering idle loop (no scheduler yet).
```

لو ظهر `NOT 8` بدل `8` فهذا يعني خطأ جسيم (النواة لم تُصرَّف فعليًا لـ x86_64) — أرسل لي المخرجات كاملة فورًا.

**لو ظهرت شاشة حمراء فيها "ERR: 0/1/2":** يعني فشل أحد الفحوصات المبكرة:
- `ERR: 0` → magic number الخاص بـ Multiboot2 غير صحيح (مشكلة في GRUB/grub.cfg)
- `ERR: 1` → المعالج الافتراضي في QEMU لا يدعم CPUID (نادر جدًا، ممكن إعداد QEMU)
- `ERR: 2` → المعالج الافتراضي لا يدعم Long Mode (تأكد إنك تستخدم `qemu-system-x86_64` وليس `qemu-system-i386`)

## بقايا من المرحلة 1 (يمكن تجاهلها الآن)

`core/i686-nova.json` ما زال موجودًا كمرجع فقط، غير مستخدم في هذه المرحلة.

## المرحلة القادمة (3): إدارة ذاكرة حقيقية

- استبدال Identity Mapping اليدوي في الأسمبلي بمدير ذاكرة Rust حقيقي (Frame Allocator)
- قراءة خريطة الذاكرة الفعلية من بنية Multiboot2 (بدل افتراض 1GB أعمى)
- Heap Allocator بسيط (`#[global_allocator]`) لتفعيل `alloc` واستخدام `Vec`/`Box` داخل النواة
- هذا هو الأساس الذي ستُبنى فوقه Capabilities وIPC لاحقًا

**جرّب هذي المرحلة أولًا وأخبرني بالنتيجة (نجاح/رسالة خطأ محددة)، ثم نبدأ المرحلة 3.**
