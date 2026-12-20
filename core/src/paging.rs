// NOVA_OS - core/src/paging.rs
//
// المكوّن 6.1: البنية الأساسية لجداول الصفحات (Page Tables) على x86_64.
// امتدَّ لاحقاً بـ 6.2 (new_address_space/switch_to: P4 خاص لكل عملية)
// و6.3 (unmap_from_shared_identity/split_huge_page: نزع فعلي لإطارات
// مكدس كل عملية من الهوية المشتركة -- العزل الحقيقي الأول في NOVA_OS).
//
// هذا الملف لا يفصل الذاكرة بين العمليات بعد -- هذا هو الهدف النهائي لكل
// المرحلة 6، لكنه يتطلب أيضًا إعادة هيكلة boot/entry.asm (نواة نصف-علوي/
// Higher-Half) وتعديل Process لحمل جدول P4 خاص به، وهو قرار معماري كبير
// يستحق مكوّنًا منفصلاً (6.2) بعد تأكيد نجاح هذا الأساس أولًا.
//
// ما يقدّمه هذا الملف تحديدًا: أدوات "التعامل مع جداول الصفحات" الحقيقية
// (قراءة/إنشاء/تعديل)، بديلاً عن الإقلاع الحالي في boot/entry.asm الذي بنى
// جدول Identity Mapping واحدًا وثابتًا لأول 1GB بالكامل عبر صفحات ضخمة
// (2MB) ولا يعرف كيف يُنشئ تعيينات جديدة أو يعدّل تعيينات قائمة.
//
// نظرية العمل (x86_64 4-Level Paging):
//   العنوان الافتراضي 64-بت (لكن فعليًا 48-بت قابلة للاستخدام، Canonical
//   Form: البتات 48-63 يجب أن تكون امتدادًا إشاريًا للبت 47) يُقسَّم إلى:
//     [47:39] فهرس PML4  (P4) -- 9 بتات -- CR3 يشير لهذا الجدول
//     [38:30] فهرس PDPT  (P3) -- 9 بتات
//     [29:21] فهرس PD    (P2) -- 9 بتات
//     [20:12] فهرس PT    (P1) -- 9 بتات
//     [11:0]  إزاحة داخل الصفحة (Offset) -- 12 بت = 4096 بايت
//   كل جدول 512 مدخلاً (بايت واحد = 8 بايت للمدخل × 512 = 4096 بايت =
//   إطار فيزيائي واحد بالضبط). كل مدخل إما "غائب" (Present=0)، أو يشير
//   لعنوان فيزيائي لجدول المستوى الأدنى التالي، أو (في P3/P2 فقط، عبر بت
//   Huge Page) يشير مباشرة لصفحة ضخمة (1GB أو 2MB) بدل جدول أدنى.
//
//   هذا بالضبط ما بناه entry.asm يدويًا: P4[0] -> P3[0] -> P2[0..511] كلها
//   صفحات ضخمة 2MB Present+Writable -- أي أن أول 1GB فيزيائي == أول 1GB
//   افتراضي، حرفيًا، للنواة وأي كود يعمل حاليًا. المشكلة الأمنية: هذا
//   الجدول الوحيد (CR3 واحد يُستخدم دائمًا) يُشارَك بين كل شيء -- لا يوجد
//   مفهوم "عملية أخرى ترى عنوانًا افتراضيًا مختلفًا لنفس الذاكرة الفيزيائية"،
//   لأن لا وجود لأكثر من جدول P4 واحد أصلًا حتى الآن.

use crate::frame_allocator::BumpFrameAllocator;

pub const ENTRY_COUNT: usize = 512;
/// حجم الصفحة العادية (غير الضخمة) = 4KB. أصبح مُستخدَماً فعلياً منذ
/// المكوّن 6.3 (process.rs يحسب عبره عدد الإطارات اللازمة لمكدس كل عملية).
pub const PAGE_SIZE: u64 = 4096;

/// العنوان الافتراضي الثابت الذي تُعيَّن عنده منطقة مكدس **كل** عملية --
/// نفس القيمة حرفياً تُستخدَم من كل عملية على حدة، لكن كل واحدة تملك جدول
/// P4 خاصاً بها (منذ 6.2) يُترجم هذا العنوان بالذات إلى إطارات فيزيائية
/// مختلفة تماماً عن أي عملية أخرى. هذا هو جوهر العزل في المكوّن 6.3:
/// نفس "الرقم"، محتوى مختلف بالكامل بلا أي تصادم أو رؤية متبادلة.
/// القيمة < 2^47 فتقع تلقائياً ضمن Canonical Form السفلي (لا حاجة لامتداد
/// إشاري)، وبعيدة تماماً عن أول 1GB المُعيَّن Identity من entry.asm.
pub const STACK_VIRT_BASE: u64 = 0x0000_7000_0000_0000;

/// نافذة افتراضية خاصة لكومة كل عملية (المكوّن 6.5) -- نفس مبدأ
/// STACK_VIRT_BASE بالضبط (نفس "الرقم" لكل عملية، محتوى فيزيائي مختلف
/// تماماً لكل واحدة). رقم مختلف تماماً عن STACK_VIRT_BASE عمداً حتى لا
/// تتداخل نافذتا المكدس والكومة داخل نفس جدول P4 الخاص بأي عملية.
pub const HEAP_VIRT_BASE: u64 = 0x0000_7100_0000_0000;

/// عنوان جدول P4 الأصلي الذي بناه entry.asm عند الإقلاع (Identity Map
/// المشترك) -- يُحفَظ مرة واحدة عبر `remember_kernel_p4()` قبل إنشاء أي
/// عملية، ليُستخدَم لاحقاً كوجهة "العودة للنواة" الصريحة (`return_to_kernel`)
/// بدل الاعتماد ضمنياً على أن آخر P4 نشط يكفي (كان هذا صحيحاً في 6.2 فقط
/// لأن كل شيء وقتها كان مشتركاً عبر الكومة؛ لم يعد كافياً بعد عزل المكدس).
static mut KERNEL_P4_PHYS: u64 = 0;

/// # Safety
/// يجب استدعاؤها مرة واحدة فقط، مبكراً جداً في kernel_main، قبل أي
/// `Process::new` أو `switch_context` -- أي وقت لاحق قد يلتقط عنوان P4
/// خاص بعملية بدل عنوان النواة الأصلي فعلياً.
pub unsafe fn remember_kernel_p4() {
    KERNEL_P4_PHYS = read_cr3();
}

pub fn kernel_p4_phys() -> u64 {
    unsafe { KERNEL_P4_PHYS }
}

/// يُرجع مرجعاً قابلاً للتعديل لجدول صفحات عند عنوان فيزيائي معلوم *بغض
/// النظر* عمّا إذا كان هذا الجدول نشطاً حالياً في CR3 أم لا -- ممكن وآمن
/// لأن أول 1GB فيزيائي بالكامل يبقى مُعيَّناً Identity عبر P4[0] المشترك
/// أياً كان الجدول النشط فعلياً (انظر شرح new_address_space أدناه).
/// # Safety
/// `phys` يجب أن يشير فعلاً لإطار مُهيَّأ كجدول صفحات صالح (عبر
/// `new_address_space` أو ما يعادلها).
pub unsafe fn table_at(phys: u64) -> &'static mut PageTable {
    &mut *(phys as *mut PageTable)
}

/// قناع بتّي لصلاحيات مدخل جدول صفحات واحد -- نفس نمط `Rights` في caps.rs
/// (بنية غلاف حول u64 بدل enum) لأنها تُخزَّن وتُدمَج كقيمة واحدة مباشرة
/// داخل المدخل الفعلي نفسه (u64 كامل، وليس حقلاً منفصلاً).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageFlags(u64);

impl PageFlags {
    pub const PRESENT: PageFlags = PageFlags(1 << 0);
    pub const WRITABLE: PageFlags = PageFlags(1 << 1);
    /// يسمح لكود مستوى مستخدم (Ring 3) بالوصول. بلا هذا البت، أي وصول من
    /// مستوى غير Ring 0 يُنتج #PF فورًا. أصبح مُستخدَماً فعلياً منذ 7.2
    /// (صفحتا كود/مكدس Ring 3 التجريبيتين في usermode.rs).
    pub const USER_ACCESSIBLE: PageFlags = PageFlags(1 << 2);
    /// صفحة ضخمة (2MB على مستوى P2، أو 1GB على مستوى P3) بدل جدول فرعي.
    /// أصبح مُستخدَماً فعلياً منذ 6.3 (`PageTableEntry::is_huge` وتفكيك
    /// `split_into_p1` عند نزع صفحة مفردة من داخل صفحة ضخمة).
    pub const HUGE_PAGE: PageFlags = PageFlags(1 << 7);
    /// منع تنفيذ الكود من هذه الصفحة (W^X). أصبح قابلاً للاستخدام فعلياً
    /// منذ المكوّن 6.4 بعد تفعيل EFER.NXE (البت 11) في boot/entry.asm --
    /// قبل ذلك كان المعالج يتجاهل هذا البت تماماً وبصمت مهما وضعناه هنا.
    pub const NO_EXECUTE: PageFlags = PageFlags(1 << 63);

    pub const fn union(self, other: PageFlags) -> PageFlags {
        PageFlags(self.0 | other.0)
    }

    const fn bits(self) -> u64 {
        self.0
    }
}

/// مدخل واحد في أي جدول صفحات (P4/P3/P2/P1) -- 8 بايت خام، لكن مغلَّف
/// لمنع الخلط بين "عنوان فيزيائي خام" و"مدخل جدول صفحات كامل" (المدخل
/// يحمل العنوان في البتات [51:12] فقط، والباقي أعلام).
#[derive(Debug, Clone, Copy)]
#[repr(transparent)]
pub struct PageTableEntry(u64);

/// قناع البتات [51:12] -- العنوان الفيزيائي الفعلي لأي مدخل، بمعزل عن
/// أعلامه. الحد 51 وليس 63 لأن المعالج الحالي (بلا 5-Level Paging) يدعم
/// فقط حتى 52 بت فيزيائي فعلي كحد أقصى نظري.
const ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;

impl PageTableEntry {
    const fn empty() -> Self {
        PageTableEntry(0)
    }

    pub fn is_present(&self) -> bool {
        (self.0 & PageFlags::PRESENT.bits()) != 0
    }

    pub fn is_writable(&self) -> bool {
        (self.0 & PageFlags::WRITABLE.bits()) != 0
    }

    pub fn is_user(&self) -> bool {
        (self.0 & PageFlags::USER_ACCESSIBLE.bits()) != 0
    }

    /// العنوان الفيزيائي الذي يشير إليه هذا المدخل (سواء كان جدولًا فرعيًا
    /// أو صفحة نهائية) -- بلا معنى إن لم يكن `is_present()` صحيحًا أولًا.
    pub fn addr(&self) -> u64 {
        self.0 & ADDR_MASK
    }

    fn set(&mut self, phys_addr: u64, flags: PageFlags) {
        debug_assert!(phys_addr & !ADDR_MASK == 0, "physical address must be 4KB-aligned and within 52 bits");
        self.0 = (phys_addr & ADDR_MASK) | flags.bits();
    }

    /// هل هذا المدخل صفحة ضخمة (2MB على مستوى P2) بدل مؤشر لجدول فرعي؟
    /// ضروري قبل أي محاولة "نزع" (unmap) صفحة 4KB مفردة من داخل نطاقها --
    /// لا يمكن التعامل مع صفحة ضخمة كأنها 512 صفحة عادية دون تفكيكها أولاً.
    pub fn is_huge(&self) -> bool {
        (self.0 & PageFlags::HUGE_PAGE.bits()) != 0
    }

    /// يُفرغ المدخل بالكامل (Present=0) -- هذا هو "النزع" (unmap) الفعلي:
    /// أي ترجمة لاحقة لهذا العنوان عبر هذا الجدول تفشل فوراً (translate
    /// يُرجع None، والمعالج نفسه يُطلق #PF عند أي وصول حقيقي).
    pub fn clear(&mut self) {
        self.0 = 0;
    }
}

/// جدول صفحات واحد: 512 مدخلًا × 8 بايت = 4096 بايت بالضبط. المحاذاة
/// الصريحة على 4096 إلزامية -- CR3 وكل مدخل أعلى يخزّن عنوان الجدول
/// الفرعي في البتات [51:12] فقط، أي يفترض ضمنيًا أن آخر 12 بت = صفر دائمًا.
#[repr(align(4096))]
pub struct PageTable {
    entries: [PageTableEntry; ENTRY_COUNT],
}

impl PageTable {
    /// يهيّئ جدولًا فارغًا بالكامل (كل مدخل Present=0) داخل إطار فيزيائي
    /// خام مُخصَّص مسبقًا -- **لا** يُنشئ الذاكرة نفسها، فقط يكتب فوقها.
    /// # Safety
    /// يجب أن يشير `frame_addr` لإطار 4KB فيزيائي محاذى وصالح بالكامل،
    /// غير مُستخدم حاليًا لأي غرض آخر (لن تُتحقَّق هذه الشروط هنا).
    unsafe fn init_at(frame_addr: u64) -> &'static mut PageTable {
        let table = frame_addr as *mut PageTable;
        (*table).entries = [PageTableEntry::empty(); ENTRY_COUNT];
        &mut *table
    }
}

impl core::ops::Index<usize> for PageTable {
    type Output = PageTableEntry;
    fn index(&self, i: usize) -> &PageTableEntry {
        &self.entries[i]
    }
}

impl core::ops::IndexMut<usize> for PageTable {
    fn index_mut(&mut self, i: usize) -> &mut PageTableEntry {
        &mut self.entries[i]
    }
}

/// يفكّك عنوانًا افتراضيًا 64-بت إلى فهارسه الأربعة (p4, p3, p2, p1)،
/// كل واحد 9 بتات كما شُرح أعلى الملف.
fn table_indices(virt: u64) -> (usize, usize, usize, usize) {
    let p4 = ((virt >> 39) & 0x1ff) as usize;
    let p3 = ((virt >> 30) & 0x1ff) as usize;
    let p2 = ((virt >> 21) & 0x1ff) as usize;
    let p1 = ((virt >> 12) & 0x1ff) as usize;
    (p4, p3, p2, p1)
}

/// يقرأ عنوان جدول P4 النشط حاليًا مباشرة من CR3. بما أن أول 1GB
/// Identity-Mapped بالكامل منذ entry.asm، هذا العنوان الفيزيائي صالح
/// أيضًا كعنوان افتراضي مباشرة -- **ملاحظة حرجة**: هذا الافتراض سيبطل
/// فور بناء نواة Higher-Half في مكوّن لاحق؛ موثَّق هنا صراحة لهذا السبب.
/// # Safety
/// المستدعي مسؤول عن ضمان عدم وجود استدعاء متزامن آخر يعدّل CR3 (لا SMP
/// بعد، نفس افتراض SCHEDULER الحالي في scheduler.rs).
pub unsafe fn active_p4() -> &'static mut PageTable {
    let cr3: u64;
    core::arch::asm!("mov {}, cr3", out(reg) cr3);
    &mut *((cr3 & ADDR_MASK) as *mut PageTable)
}

/// ينشئ جدول P4 جديداً تماماً لعملية جديدة، وينسخ إليه **فقط** المدخل
/// رقم 0 من P4 النشط حالياً (النواة) -- وهو المدخل الذي يشير إلى P3 الذي
/// بناه entry.asm أصلاً ويُغطي كامل Identity Map لأول 1GB. نسخ المدخل
/// (وليس محتوى الجدول الذي يشير إليه) يعني أن كل العمليات **تشارك نفس**
/// جدول P3/P2 الخاص بالنواة فعلياً -- قرار مقصود لهذا المكوّن (6.2):
/// عزل جزئي فقط (كل عملية تملك P4 خاصاً بها، أي هوية عنونة مستقلة على
/// مستوى الجدول الأعلى)، مع إبقاء النواة وأول 1GB مرئيين للجميع كما هم
/// الآن -- **وليس** عزل ذاكرة كامل بعد. عزل حقيقي لمناطق كل عملية عن
/// الأخرى (خارج نطاق P4[0] المشترك) هو مكوّن لاحق منفصل.
pub fn new_address_space(allocator: &mut BumpFrameAllocator) -> u64 {
    let frame = allocator
        .allocate_frame()
        .expect("paging: نفدت الذاكرة الفيزيائية أثناء إنشاء عنوان افتراضي جديد لعملية");

    let new_p4 = unsafe { PageTable::init_at(frame.start_address) };
    unsafe {
        let active = active_p4();
        new_p4[0] = active[0]; // نسخ المدخل فقط -- Copy، لا يلمس P3 الأصلي
    }
    frame.start_address
}

/// يقرأ عنوان P4 الفيزيائي النشط حالياً من CR3 -- أداة تحقق/اختبار بحتة
/// (تُستخدم من main.rs لإثبات أن كل عملية تحمل CR3 مختلفاً فعلياً أثناء
/// تنفيذها)، وليست جزءاً من مسار الترجمة الحرج.
pub fn read_cr3() -> u64 {
    let cr3: u64;
    unsafe {
        core::arch::asm!("mov {}, cr3", out(reg) cr3);
    }
    cr3 & ADDR_MASK
}

/// يبدّل جدول P4 النشط فعلياً عبر كتابة CR3 مباشرة -- هذا وحده كافٍ على
/// x86_64 لتفريغ TLB بالكامل تلقائياً (خلافاً لـ invlpg التي تفرّغ مدخلاً
/// واحداً فقط)، لذا لا حاجة لأي استدعاء flush إضافي بعد هذه العملية.
/// # Safety
/// `phys_p4` يجب أن يشير لجدول P4 صالح ومُهيَّأ بالكامل (عبر
/// `new_address_space` أو ما يعادلها)، وإلا فأي وصول ذاكرة تالٍ (بما فيه
/// أول تعليمة تُنفَّذ بعد هذه الدالة نفسها) سينتج Page Fault فوري.
#[inline(always)]
pub unsafe fn switch_to(phys_p4: u64) {
    core::arch::asm!("mov cr3, {}", in(reg) phys_p4);
}

/// يجد الجدول الفرعي المُشار إليه من مدخل معيّن، أو يُنشئ واحدًا جديدًا
/// فارغًا (عبر المخصص) إن لم يكن موجودًا بعد -- هذا هو "الإنشاء الكسول"
/// (Lazy Creation) القياسي لجداول الصفحات: لا نحجز P3/P2/P1 كاملة مقدّمًا
/// لكل عنوان افتراضي ممكن (سيستهلك ذلك ذاكرة هائلة بلا فائدة)، بل فقط
/// عند أول تعيين (map) فعلي يحتاجها.
fn next_table_or_create<'a>(
    entry: &'a mut PageTableEntry,
    allocator: &mut BumpFrameAllocator,
) -> &'a mut PageTable {
    if !entry.is_present() {
        let frame = allocator
            .allocate_frame()
            .expect("paging: نفدت الذاكرة الفيزيائية أثناء إنشاء جدول صفحات جديد");
        // أعلام الجدول الوسيط نفسه فضفاضة عمدًا (Writable+User) -- التقييد
        // الفعلي (مثلاً منع الكتابة، منع مستوى المستخدم) يُفرَض على المدخل
        // *النهائي* في P1 فقط، وليس على الجداول الوسيطة التي تقودك إليه.
        // هذه قاعدة معمارية ثابتة في x86_64، وليست اختيارًا هنا.
        entry.set(
            frame.start_address,
            PageFlags::PRESENT
                .union(PageFlags::WRITABLE)
                .union(PageFlags::USER_ACCESSIBLE),
        );
        unsafe {
            PageTable::init_at(frame.start_address);
        }
    }
    unsafe { &mut *(entry.addr() as *mut PageTable) }
}

/// يعيّن عنوانًا افتراضيًا واحدًا (صفحة 4KB) إلى إطار فيزيائي محدَّد، منشئًا
/// أي جداول وسيطة (P3/P2/P1) ناقصة تلقائيًا عبر `allocator`. هذه هي
/// العملية الجوهرية الوحيدة التي كانت غائبة تمامًا في entry.asm (الذي
/// يبني جدولًا ثابتًا واحدًا فقط عند الإقلاع ولا يعرف "تعيين إضافي لاحقًا").
pub fn map_to(p4: &mut PageTable, virt: u64, phys: u64, flags: PageFlags, allocator: &mut BumpFrameAllocator) {
    let (i4, i3, i2, i1) = table_indices(virt);
    let p3 = next_table_or_create(&mut p4[i4], allocator);
    let p2 = next_table_or_create(&mut p3[i3], allocator);
    let p1 = next_table_or_create(&mut p2[i2], allocator);
    p1[i1].set(phys, flags.union(PageFlags::PRESENT));
}

/// يترجم عنوانًا افتراضيًا إلى عنوانه الفيزيائي المقابل بالمشي يدويًا عبر
/// الجداول الأربعة (بلا الاعتماد على المعالج/TLB) -- أداة تشخيص وتحقق بحتة،
/// تُستخدم في الاختبار أدناه لإثبات أن `map_to` وضعت ما نتوقعه فعليًا.
pub fn translate(p4: &PageTable, virt: u64) -> Option<u64> {
    let (i4, i3, i2, i1) = table_indices(virt);
    let offset = virt & 0xfff;

    let e4 = &p4[i4];
    if !e4.is_present() {
        return None;
    }
    let p3 = unsafe { &*(e4.addr() as *const PageTable) };

    let e3 = &p3[i3];
    if !e3.is_present() {
        return None;
    }
    let p2 = unsafe { &*(e3.addr() as *const PageTable) };

    let e2 = &p2[i2];
    if !e2.is_present() {
        return None;
    }
    let p1 = unsafe { &*(e2.addr() as *const PageTable) };

    let e1 = &p1[i1];
    if !e1.is_present() {
        return None;
    }
    Some(e1.addr() | offset)
}

pub const USER_VIRT_MIN: u64 = 0x0000_0000_0020_0000;
pub const USER_VIRT_MAX: u64 = 0x0000_7200_0000_0000;

/// Translates a Ring 3 user virtual address only if all levels grant USER_ACCESSIBLE
/// (and WRITABLE when `require_write` is true).
pub fn translate_user_checked(p4: &PageTable, virt: u64, require_write: bool) -> Result<u64, i64> {
    if virt < USER_VIRT_MIN || virt >= USER_VIRT_MAX {
        return Err(-2); // NOVA_ERR_NO_PERMISSION
    }
    let (i4, i3, i2, i1) = table_indices(virt);
    let offset = virt & 0xfff;

    let e4 = &p4[i4];
    if !e4.is_present() {
        return Err(-40); // NOVA_ERR_PAGE_FAULT
    }
    if !e4.is_user() || (require_write && !e4.is_writable()) {
        return Err(-2);
    }
    let p3 = unsafe { &*(e4.addr() as *const PageTable) };

    let e3 = &p3[i3];
    if !e3.is_present() {
        return Err(-40);
    }
    if !e3.is_user() || (require_write && !e3.is_writable()) {
        return Err(-2);
    }
    let p2 = unsafe { &*(e3.addr() as *const PageTable) };

    let e2 = &p2[i2];
    if !e2.is_present() {
        return Err(-40);
    }
    if e2.is_huge() || !e2.is_user() || (require_write && !e2.is_writable()) {
        return Err(-2);
    }
    let p1 = unsafe { &*(e2.addr() as *const PageTable) };

    let e1 = &p1[i1];
    if !e1.is_present() {
        return Err(-40);
    }
    if !e1.is_user() || (require_write && !e1.is_writable()) {
        return Err(-2);
    }
    Ok(e1.addr() | offset)
}

pub fn validate_user_range(
    p4: &PageTable,
    user_ptr: u64,
    len: usize,
    require_write: bool,
) -> Result<(), i64> {
    if user_ptr == 0 || len == 0 {
        return Err(-1); // NOVA_ERR_INVALID_ARG
    }
    let end = match user_ptr.checked_add(len as u64) {
        Some(e) => e,
        None => return Err(-8), // NOVA_ERR_OVERFLOW
    };
    if user_ptr < USER_VIRT_MIN || end > USER_VIRT_MAX {
        return Err(-2); // NOVA_ERR_NO_PERMISSION
    }
    let mut page = user_ptr & !0xfff;
    let last_page = (end - 1) & !0xfff;
    while page <= last_page {
        translate_user_checked(p4, page, require_write)?;
        page = page.saturating_add(PAGE_SIZE);
    }
    Ok(())
}

pub unsafe fn copy_from_user(p4: &PageTable, dst: &mut [u8], user_ptr: u64) -> Result<(), i64> {
    validate_user_range(p4, user_ptr, dst.len(), false)?;
    let mut copied = 0usize;
    while copied < dst.len() {
        let va = user_ptr + copied as u64;
        let phys = translate_user_checked(p4, va, false)?;
        let page_rem = 4096usize - ((va & 0xfff) as usize);
        let chunk = core::cmp::min(dst.len() - copied, page_rem);
        core::ptr::copy_nonoverlapping(phys as *const u8, dst[copied..].as_mut_ptr(), chunk);
        copied += chunk;
    }
    Ok(())
}

pub unsafe fn copy_to_user(p4: &PageTable, user_ptr: u64, src: &[u8]) -> Result<(), i64> {
    validate_user_range(p4, user_ptr, src.len(), true)?;
    let mut copied = 0usize;
    while copied < src.len() {
        let va = user_ptr + copied as u64;
        let phys = translate_user_checked(p4, va, true)?;
        let page_rem = 4096usize - ((va & 0xfff) as usize);
        let chunk = core::cmp::min(src.len() - copied, page_rem);
        core::ptr::copy_nonoverlapping(src[copied..].as_ptr(), phys as *mut u8, chunk);
        copied += chunk;
    }
    Ok(())
}

/// يفرّغ مدخل TLB الخاص بعنوان افتراضي واحد بعد تعديل تعيينه -- المعالج
/// يخزّن ترجمات سابقة مؤقتًا (TLB) ولا يعيد قراءتها من الجداول تلقائيًا
/// عند تعديلها يدويًا؛ بلا هذا، قراءة/كتابة فورية لنفس العنوان بعد `map_to`
/// قد تستخدم ترجمة قديمة خاطئة (أو تفشل بصمت إن لم تكن مُخزَّنة أصلًا --
/// لهذا اختبارنا أدناه ناجح حتى بدونها، لكن تركها غيابًا سيكون علة كامنة
/// خطيرة فور إعادة استخدام نفس العنوان الافتراضي لتعيين مختلف لاحقًا).
pub fn flush_tlb_entry(virt: u64) {
    unsafe {
        core::arch::asm!("invlpg [{}]", in(reg) virt);
    }
}

/// يُلغي تعيين صفحة 4KB افتراضية من جدول الصفحات المعطى (المرحلة 10).
pub fn unmap(p4: &mut PageTable, virt: u64) {
    let (i4, i3, i2, i1) = table_indices(virt);
    let e4 = &mut p4[i4];
    if !e4.is_present() { return; }
    let p3 = unsafe { &mut *(e4.addr() as *mut PageTable) };

    let e3 = &mut p3[i3];
    if !e3.is_present() { return; }
    let p2 = unsafe { &mut *(e3.addr() as *mut PageTable) };

    let e2 = &mut p2[i2];
    if !e2.is_present() || e2.is_huge() { return; }
    let p1 = unsafe { &mut *(e2.addr() as *mut PageTable) };

    p1[i1].clear();
}

/// يحوّل مدخل P2 من "صفحة ضخمة 2MB" إلى "مؤشر لجدول P1 عادي بـ512 مدخل
/// 4KB" يحمل **نفس** التعيينات الأصلية تماماً (Present+Writable فقط، بلا
/// User -- طبق الأصل من entry.asm) -- خطوة تحضيرية إلزامية قبل إمكانية
/// نزع صفحة 4KB واحدة بمفردها دون التأثير على بقية الـ2MB المحيطة بها.
/// لا تفعل شيئاً إن كان المدخل مُفكَّكاً بالفعل (Idempotent).
fn split_huge_page(p2_entry: &mut PageTableEntry, allocator: &mut BumpFrameAllocator) {
    if !p2_entry.is_huge() {
        return; // فُكِّك مسبقاً من نزع سابق لإطار آخر داخل نفس الـ2MB
    }

    let huge_base = p2_entry.addr(); // عنوان بداية الـ2MB (محاذى تلقائياً)
    let frame = allocator
        .allocate_frame()
        .expect("paging: نفدت الذاكرة الفيزيائية أثناء تفكيك صفحة ضخمة");

    let p1 = unsafe { PageTable::init_at(frame.start_address) };
    for i in 0..ENTRY_COUNT {
        let page_phys = huge_base + (i as u64) * PAGE_SIZE;
        p1[i].set(page_phys, PageFlags::PRESENT.union(PageFlags::WRITABLE));
    }

    // استبدال مدخل P2 نفسه: من صفحة ضخمة مباشرة إلى مؤشر لجدول P1 الجديد
    // -- بلا HUGE_PAGE هذه المرة.
    p2_entry.set(frame.start_address, PageFlags::PRESENT.union(PageFlags::WRITABLE));
}

/// **قلب العزل الحقيقي في المكوّن 6.3**: ينزع إطاراً فيزيائياً واحداً
/// (4KB) نهائياً من جدول الهوية المشترك (Identity Map الذي بناه entry.asm
/// ويُشارَك عبر P4[0] بين كل العمليات) -- بعدها، هذا الإطار لا يُقرأ ولا
/// يُكتب عبر عنوانه الفيزيائي القديم (virt == phys) من **أي** جدول P4،
/// بما فيها جدول النواة نفسه. الوصول الوحيد المتبقي إليه هو عبر أي تعيين
/// خاص صريح آخر (مثلاً نافذة مكدس عملية عبر `map_to`، إن وُجدت).
///
/// # Safety
/// يجب استدعاؤها فقط بينما جدول النواة الأصلي (أو أي جدول P4[0] منه
/// مشتق) لا يزال نشطاً فعلياً في CR3 -- وهو الحال دائماً أثناء `Process::new`
/// (قبل أي جدولة). `phys_addr` يجب أن يكون محاذى 4KB وواقعاً فعلاً ضمن
/// أول 1GB (نطاق Identity Map الأصلي)، وإلا فلا معنى لهذه العملية.
pub fn unmap_from_shared_identity(phys_addr: u64, allocator: &mut BumpFrameAllocator) {
    debug_assert!(phys_addr % PAGE_SIZE == 0, "phys_addr must be 4KB-aligned");

    let virt = phys_addr; // صحيح فقط لأن هذا النطاق لا يزال Identity Map
    let (i4, i3, i2, i1) = table_indices(virt);

    unsafe {
        let p4 = active_p4();
        let p3 = &mut *(p4[i4].addr() as *mut PageTable);
        let p2 = &mut *(p3[i3].addr() as *mut PageTable);

        split_huge_page(&mut p2[i2], allocator);

        let p1 = &mut *(p2[i2].addr() as *mut PageTable);
        p1[i1].clear();
    }
    flush_tlb_entry(virt);
}
