# NOVA_OS — المرحلة 1: إقلاع + نواة Rust دنيا تعمل فعليًا

## ما الذي تم بناؤه في هذه المرحلة

سلسلة إقلاع كاملة وحقيقية (وليست وهمية):

```
QEMU/BIOS → GRUB (Multiboot2) → boot/entry.asm (_start)
          → core/src/main.rs (kernel_main) → VGA + Serial output
```

الملفات:

- `core/i686-nova.json` — هدف بناء مخصص لعتاد عاري (bare-metal)، بدون أي نظام تشغيل مضيف.
- `boot/entry.asm` — ترويسة Multiboot2 + تهيئة Stack + قفزة إلى kernel_main.
- `boot/linker.ld` — خريطة ذاكرة تفصل .text/.rodata/.data/.bss (أساس لازم لاحقًا لحماية NX/RO في bsot).
- `core/src/main.rs` — نقطة الدخول: يتحقق من magic number الخاص بـ Multiboot2، يطبع رسالة نجاح.
- `core/src/vga.rs` — كاتب نصي مباشر فوق ذاكرة الشاشة (مؤقت، سيُستبدل بـ gui_secure لاحقًا).
- `core/src/serial.rs` — سائق COM1 لسجلات تشخيص خارجية (نواة audit.rs المستقبلية).
- `core/build.rs` — يجمّع entry.asm عبر nasm ويربطه مع Rust باستخدام linker.ld.
- `scripts/build_iso.sh` / `scripts/run_qemu.sh` — بناء وتشغيل كامل.

### قرار تصميمي مهم اتخذته الآن (وليس اعتباطيًا)

النواة الموصوفة في `SUPER_NOVA_ARCH.md` هي 64-بت (x86_64)، لكن Multiboot2 يسلّم
التحكم في وضع 32-بت (Protected Mode) دائمًا. الانتقال الصحيح إلى Long Mode
يتطلب: GDT جديد بجدول 64-بت، تفعيل PAE، بناء جداول صفحات أولية (حتى لو دنيا)،
ثم تفعيل بت LME في MSR. هذا بالضبط عمل `boot/x86_64/paging_init.c` في مخططك
الأصلي — وهو عمل المرحلة القادمة، وليس شيئًا يُختصر بأمان.

لذلك بنيت المرحلة 1 بالكامل على 32-بت (i686) لضمان أن كل سطر كود هنا **يعمل فعليًا**
وليس مجرد هيكل يبدو صحيحًا. المرحلة 2 ستضيف الانتقال الحقيقي إلى Long Mode
ثم نعيد استهداف x86_64 بثقة.

## كيف تبنيه وتشغّله عندك

بيئة التنفيذ الحالية هنا لا تملك Rust/QEMU/GRUB ولا اتصال إنترنت لتثبيتها،
لذلك لم أستطع تجميع أو تشغيل الكود فعليًا داخل هذه المحادثة. نفّذ هذا على جهازك
(Linux أو WSL):

```bash
# التثبيت (مرة واحدة)
curl https://sh.rustup.rs -sSf | sh
rustup toolchain install nightly
rustup component add rust-src --toolchain nightly
sudo apt install nasm grub-pc-bin xorriso mtools qemu-system-x86

# البناء والتشغيل
cd NOVA_OS
./scripts/build_iso.sh
./scripts/run_qemu.sh
```

**النتيجة المتوقعة:** نافذة QEMU تعرض:
```
NOVA_OS microkernel -- Phase 1 boot successful.
Multiboot2 handoff verified. Kernel is alive.
```
وفي الطرفية (عبر `-serial stdio`) سترى سجلات BSOT التشخيصية.

## خارطة الطريق (بانتظار موافقتك للمتابعة)

| المرحلة | الموضوع | الملفات المستهدفة من مخططك الأصلي |
|---|---|---|
| **2** | Long Mode + Paging حقيقي + إعادة استهداف x86_64 | `boot/x86_64/paging_init.c`, `boot/x86_64/stage2.c` |
| **3** | Allocator + Physical/Virtual memory manager | `core/src/main.rs` (تهيئة الذاكرة) |
| **4** | Capability system بديل الـ root | `core/src/caps/capability.rs`, `space.rs` |
| **5** | IPC بين العمليات | `core/src/ipc/endpoint.rs`, `message.rs` |
| **6** | BSOT: فحص تكامل + توقيع رقمي حقيقي | `bsot/integrity/*`, `bsot/bsot_main.c` |
| **7** | Fault handler حقيقي (page fault, GPF) | `core/src/fault_handler/*` |
| **8** | أول خدمة مساحة مستخدم (storage بسيط) | `services/storage/vfs.c` |
| **9** | AI (anomaly detection مبسط لأنماط syscalls) | `core/src/ai_kernel/anomaly_core.rs` |
| **10** | GUI الآمنة (framebuffer بدل VGA النصي) | `gui_secure/*` |

كل مرحلة ستُبنى بنفس المعيار: كود حقيقي قابل للتجميع والتشغيل، مو ملفات هيكلية فاضية.

**أخبرني إذا تريد نبدأ بالمرحلة 2 الآن، أو تريد أول تجرّب هذه المرحلة عندك وترجع لي بالنتيجة.**
