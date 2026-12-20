// NOVA_OS - core/src/pic.rs
//
// إعادة توجيه شريحتَي PIC 8259 (Master + Slave) بعيداً عن المتجهات 0-31
// المحجوزة لاستثناءات المعالج الداخلية، وبرمجة PIT (Programmable Interval
// Timer) لتوليد IRQ0 بمعدل منتظم يمكن التحكم به.
//
// افتراضياً، PIC1 يستخدم المتجهات 0-7 وPIC2 يستخدم 8-15 -- هذا يتصادم
// مباشرة مع استثناءات المعالج (Divide-by-Zero=0، Double Fault=8، إلخ).
// لو لم نُعِد التوجيه، فإن IRQ0 (المؤقت) سيبدو للمعالج مطابقاً تماماً
// لاستثناء Divide-by-Zero -- خلط كارثي بين "حدث عادي متكرر" و"خطأ برمجي
// قاتل" لا يمكن تمييزهما إطلاقاً.

const PIC1_COMMAND: u16 = 0x20;
const PIC1_DATA: u16 = 0x21;
const PIC2_COMMAND: u16 = 0xA0;
const PIC2_DATA: u16 = 0xA1;

const PIT_CHANNEL0: u16 = 0x40;
const PIT_COMMAND: u16 = 0x43;
const PIT_BASE_FREQUENCY: u32 = 1_193_182; // تردد PIT الثابت فيزيائياً (Hz)

pub unsafe fn outb(port: u16, value: u8) {
    core::arch::asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
}

pub unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    core::arch::asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags));
    value
}

pub unsafe fn write_port_u8(port: u16, value: u8) {
    outb(port, value);
}

pub unsafe fn read_port_u8(port: u16) -> u8 {
    inb(port)
}

/// تأخير قصير جداً عبر كتابة على منفذ غير مستخدم (0x80، تقليد شائع منذ
/// حقبة DOS) -- بعض شرائح PIC القديمة لا تستوعب أوامر ICW المتتالية بلا
/// أي تأخير بينها. بدون هذا، إعادة التوجيه قد تفشل بصمت على عتاد حقيقي
/// (نادراً ما يظهر في QEMU، لكنه ضروري للتوافق الفعلي).
unsafe fn io_wait() {
    outb(0x80, 0);
}

/// يُعيد توجيه PIC1/PIC2 للمتجهين offset1/offset2، ويُقنّع (Mask) كل
/// المقاطعات مبدئياً -- المستدعي يُفعّل صراحة فقط ما يحتاجه عبر
/// unmask_irq (مبدأ "الحد الأدنى من الصلاحيات" حتى على مستوى العتاد).
///
/// # Safety
/// يجب استدعاؤها مرة واحدة فقط عند الإقلاع، وقبل idt::enable_interrupts().
pub unsafe fn remap_and_mask(offset1: u8, offset2: u8) {
    const ICW1_INIT: u8 = 0x11; // بدء تسلسل التهيئة + ICW4 مطلوب
    const ICW4_8086: u8 = 0x01; // وضع 8086/88 (وليس 8080 القديم)

    outb(PIC1_COMMAND, ICW1_INIT);
    io_wait();
    outb(PIC2_COMMAND, ICW1_INIT);
    io_wait();

    outb(PIC1_DATA, offset1); // ICW2: عنوان المتجه الأساسي لـ PIC1
    io_wait();
    outb(PIC2_DATA, offset2); // ICW2: عنوان المتجه الأساسي لـ PIC2
    io_wait();

    outb(PIC1_DATA, 0b0100); // ICW3: يوجد Slave متصل على IRQ2 (بت رقم 2)
    io_wait();
    outb(PIC2_DATA, 2); // ICW3: هوية الـ Slave نفسه (متصل بـ IRQ2 من Master)
    io_wait();

    outb(PIC1_DATA, ICW4_8086);
    io_wait();
    outb(PIC2_DATA, ICW4_8086);
    io_wait();

    // قناع كل المقاطعات (0xFF = كل البتات معطّلة) -- الحد الأدنى الآمن
    // كنقطة بداية. المستدعي يُفعّل فقط ما يحتاجه صراحة بعد هذا مباشرة.
    outb(PIC1_DATA, 0xFF);
    outb(PIC2_DATA, 0xFF);
}

/// يُلغي القناع (Unmask) عن IRQ محدد، مُفعِّلاً وصوله فعلياً للمعالج.
///
/// # Safety
/// يجب أن يكون remap_and_mask قد استُدعي مسبقاً.
pub unsafe fn unmask_irq(irq: u8) {
    let (port, line) = if irq < 8 {
        (PIC1_DATA, irq)
    } else {
        (PIC2_DATA, irq - 8)
    };
    let current_mask = inb(port);
    outb(port, current_mask & !(1 << line));
}

/// عكس unmask_irq -- يمنع IRQ المحدد من الوصول للمعالج من مصدره في الـPIC
/// نفسه، وليس فقط عبر تعطيل IF (cli) على المعالج. الفرق مهم: cli تمنع
/// المعالج من خدمة المقاطعة الواردة، لكن الـPIC قد لا يزال يعتقد أنها
/// مُرسَلة؛ إقناع الـPIC نفسه بعدم إرسالها إطلاقاً أقوى وأكثر حسماً.
#[allow(dead_code)]
pub unsafe fn mask_irq(irq: u8) {
    let (port, line) = if irq < 8 {
        (PIC1_DATA, irq)
    } else {
        (PIC2_DATA, irq - 8)
    };
    let current_mask = inb(port);
    outb(port, current_mask | (1 << line));
}

/// يُرسل إشارة "انتهيت من معالجة هذه المقاطعة" (End Of Interrupt) --
/// بدونها، الـ PIC يعتقد أن IRQ0 "ما زال قيد المعالجة" ولن يُرسل أبداً
/// أي IRQ0 تالياً، مهما مرّ من وقت. هذا خطأ شائع جداً يُنتج "مقاطعة واحدة
/// فقط ثم صمت تام" -- عرضه المميز هو عدم وجود أي رسالة خطأ إطلاقاً.
///
/// # Safety
/// يجب استدعاؤها من داخل معالج مقاطعة فعلي فقط، وبعد معالجتها بالكامل.
pub unsafe fn send_eoi(irq: u8) {
    const EOI: u8 = 0x20;
    if irq >= 8 {
        outb(PIC2_COMMAND, EOI); // لو جاءت من Slave، يجب إعلامه هو أيضاً
    }
    outb(PIC1_COMMAND, EOI);
}

/// يبرمج القناة صفر من PIT لتوليد IRQ0 بالتردد المطلوب (Hz) بدل المعدل
/// الافتراضي البطيء (~18.2Hz، غير عملي لاختبار تفاعلي).
///
/// # Safety
/// عملية I/O مباشرة على عتاد حقيقي/محاكى -- آمنة الاستدعاء في أي وقت،
/// لكن منطقياً يجب أن تحدث قبل تفعيل sti.
pub unsafe fn init_pit(frequency_hz: u32) {
    let divisor = (PIT_BASE_FREQUENCY / frequency_hz) as u16;
    // 0x36 = Channel 0, Access mode: lobyte/hibyte, Mode 3 (Square Wave)
    outb(PIT_COMMAND, 0x36);
    outb(PIT_CHANNEL0, (divisor & 0xFF) as u8);
    outb(PIT_CHANNEL0, ((divisor >> 8) & 0xFF) as u8);
}
