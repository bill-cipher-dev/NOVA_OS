// NOVA_OS - core/src/spinlock.rs
//
// قفل دوّار (Spinlock) بدائي لكن حقيقي: يعتمد على عملية معالج ذرية واحدة
// (compare_exchange) وليس على أي افتراض حول عدد الأنوية أو المقاطعات.
// هذا يستبدل اعتماد heap_allocator.rs السابق على `unsafe impl Sync` الوهمي
// الذي كان يفترض ضمنيًا "لا يوجد تزامن حقيقي بعد" -- الآن الحماية فعلية
// بغض النظر عن هذا الافتراض.
//
// ملاحظة مهمة للمرحلة القادمة (عند تفعيل المقاطعات): هذا القفل *لا* يُعطّل
// المقاطعات أثناء الاحتفاظ به. لو استُدعي alloc/dealloc من معالج مقاطعة
// أثناء أن الكود العادي يحمل القفل بالفعل على نفس النواة، سيحدث Deadlock
// (المقاطعة ستنتظر قفلاً لن يُحرَّر أبدًا لأن حاملة القفل معلّقة بسبب
// المقاطعة نفسها). الحل القادم: قفل يُعطّل المقاطعات أثناء الحيازة
// (interrupt-safe spinlock) قبل تفعيل أي IRQ يستخدم alloc/dealloc.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

pub struct Spinlock<T> {
    locked: AtomicBool,
    data: UnsafeCell<T>,
}

// # Safety
// آمن فعليًا (وليس افتراضًا مؤقتًا كما في السابق): الوصول لـ `data` يمر
// دائمًا عبر `lock()`، والذي يضمن عبر `compare_exchange` أن نواة تنفيذ
// واحدة فقط تحمل حق الوصول في أي لحظة.
unsafe impl<T: Send> Sync for Spinlock<T> {}

pub struct SpinlockGuard<'a, T> {
    lock: &'a Spinlock<T>,
}

impl<T> Spinlock<T> {
    pub const fn new(data: T) -> Self {
        Spinlock {
            locked: AtomicBool::new(false),
            data: UnsafeCell::new(data),
        }
    }

    /// يحصل على القفل، وينتظر بانشغال (busy-wait) إن كان مُحتجَزاً بالفعل.
    /// `Acquire`/`Release` هنا ليسا اختيارًا تجميليًا: يضمنان أن كل كتابة
    /// حدثت *قبل* تحرير القفل مرئية بالكامل لأي طرف يحصل عليه *بعد* ذلك --
    /// بدونهما، قد يرى المعالج (بسبب إعادة الترتيب) بيانات غير مكتملة.
    pub fn lock(&self) -> SpinlockGuard<'_, T> {
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        SpinlockGuard { lock: self }
    }
}

impl<'a, T> Deref for SpinlockGuard<'a, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.lock.data.get() }
    }
}

impl<'a, T> DerefMut for SpinlockGuard<'a, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.lock.data.get() }
    }
}

impl<'a, T> Drop for SpinlockGuard<'a, T> {
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
    }
}
