// NOVA_OS - core/src/scheduler.rs
//
// جدولة Round-Robin متقدمة (المرحلة 8):
// 1) تعاونية (Cooperative): عبر yield_now() -- تتنازل طوعاً للعملية الجاهزة التالية.
// 2) استباقية (Preemptive): عبر on_timer_tick() -- تنتزع التنفيذ قسرياً.
// 3) دورة حياة مستقلة (Independent Exit): عبر exit_current_process() -- تنهي
//    العملية وتسمح للبقية بالاستمرار دون إيقاف النظام بأكمله (المرحلة 8.1).
// 4) حظر وإيقاظ تلقائي (Blocking IPC & Wakeup): عبر block_current_process()
//    و unblock_first_waiting() (المرحلة 8.2).

use crate::caps::ObjectId;
use crate::paging;
use crate::process::{switch_context, Context, Process, ProcessState};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// عدد التبديلات القسرية قبل أن يقرر المؤقت نفسه إنهاء الاختبار والعودة
/// نهائياً للنواة في اختبارات الـ Preemption.
const PREEMPT_TICK_LIMIT: u64 = 6;

/// يُفعِّل/يُعطِّل ما إذا كان المؤقت يجب أن يفرض تبديل سياق فعلياً عند كل دقة.
pub static PREEMPTION_ENABLED: AtomicBool = AtomicBool::new(false);

static PREEMPT_TICKS: AtomicU64 = AtomicU64::new(0);

/// يُستدعى من داخل timer_handler_rust عند كل دقة مؤقت حقيقية.
/// # Safety
/// يُستدعى فقط من سياق معالج مقاطعة فعلي (idt::timer_handler_rust).
pub unsafe fn on_timer_tick() {
    if !PREEMPTION_ENABLED.load(Ordering::Relaxed) {
        return;
    }

    let n = PREEMPT_TICKS.fetch_add(1, Ordering::Relaxed) + 1;
    if n >= PREEMPT_TICK_LIMIT {
        PREEMPTION_ENABLED.store(false, Ordering::Relaxed);
        return_to_kernel();
    }

    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    let old_idx = sched.current;

    if let Some(new_idx) = sched.find_next_ready(old_idx) {
        if new_idx == old_idx {
            return;
        }

        if sched.processes[old_idx].state == ProcessState::Running {
            sched.processes[old_idx].state = ProcessState::Ready;
        }
        sched.processes[new_idx].state = ProcessState::Running;
        sched.current = new_idx;

        let old_ctx: *mut Context = &mut sched.processes[old_idx].context;
        let new_ctx: *const Context = &sched.processes[new_idx].context;
        crate::ALLOCATOR.set_current_heap(&sched.processes[new_idx].heap as *const _);
        switch_context(old_ctx, new_ctx, sched.processes[new_idx].page_table_phys);

        crate::idt::enable_interrupts();
    }
}

/// يُصفّر عدّاد التبديلات القسرية.
pub fn reset_preemption_counter() {
    PREEMPT_TICKS.store(0, Ordering::Relaxed);
}

/// يُرجع مرجعاً للعملية الجارية تنفيذها حالياً.
/// # Safety
/// يجب أن يكون Scheduler مُهيَّأً فعلاً وعملية واحدة على الأقل قيد التنفيذ.
pub unsafe fn current_process() -> &'static mut Process {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    &mut sched.processes[sched.current]
}

/// يُرجع فهرس العملية الحالية في مصفوفة الجدولة.
#[allow(dead_code)]
pub unsafe fn current_process_index() -> usize {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    sched.current
}

pub struct Scheduler {
    processes: Vec<Process>,
    current: usize,
}

impl Scheduler {
    pub fn new() -> Self {
        Scheduler {
            processes: Vec::new(),
            current: 0,
        }
    }

    pub fn spawn(&mut self, process: Process) {
        self.processes.push(process);
    }

    /// يُنظِّف موارد كل عملية بأمان قبل إسقاط هذا الـ Scheduler:
    /// يُبدِّل لجدول صفحات كل عملية، يُسند الكومة الصحيحة للـ ALLOCATOR،
    /// يُفرغ CapTable الخاصة بها (فيحرِّر ذاكرتها من الكومة الصحيحة)،
    /// ثم يعود لجدول النواة. بدون هذا، إسقاط Scheduler تحت P4 النواة
    /// يؤدي لـ Page Fault لأن CapTable's Vec تُخصَّص في الكومة الخاصة
    /// بالعملية (0x7100_0000_0000) وهي غير مُعيَّنة في P4 النواة.
    pub unsafe fn cleanup(mut self) {
        for proc in &mut self.processes {
            paging::switch_to(proc.page_table_phys);
            crate::ALLOCATOR.set_current_heap(&proc.heap as *const _);
            proc.caps.clear_entries();
            crate::ALLOCATOR.use_kernel_heap();
            paging::switch_to(paging::kernel_p4_phys());
        }
        // الآن الـ Vec داخل كل CapTable فارغة وسيُسقَط self بأمان تحت P4 النواة
    }

    pub fn find_next_ready(&self, from_idx: usize) -> Option<usize> {
        crate::ai_kernel::ai_scheduler::select_next_ready(self, from_idx)
    }

    pub fn process_len(&self) -> usize {
        self.processes.len()
    }

    pub fn process_at(&self, idx: usize) -> Option<&Process> {
        self.processes.get(idx)
    }
}

pub fn current_pid() -> Option<u64> {
    let sched = unsafe { (&*(&raw const SCHEDULER)).as_ref()? };
    sched.processes.get(sched.current).map(|p| p.pid)
}

pub fn snapshot_process_states(out: &mut [(u64, ProcessState); 16]) -> usize {
    let sched = match unsafe { (&*(&raw const SCHEDULER)).as_ref() } {
        Some(s) => s,
        None => return 0,
    };
    let n = core::cmp::min(sched.processes.len(), out.len());
    for i in 0..n {
        out[i] = (sched.processes[i].pid, sched.processes[i].state);
    }
    n
}

/// السجل الوحيد للـ Scheduler في النظام.
pub static mut SCHEDULER: Option<Scheduler> = None;

/// Context خاص بـ kernel_main نفسه.
static mut KERNEL_RETURN: Context = Context { rsp: 0 };

/// يُهيّئ الـ Scheduler العام -- يُنظِّف القديم أولاً إن وُجد.
pub unsafe fn init_scheduler(scheduler: Scheduler) {
    if let Some(old) = (&mut *(&raw mut SCHEDULER)).take() {
        // تنظيف آمن: يُفرغ CapTables تحت جداول الصفحات الصحيحة لكل عملية
        // قبل إسقاط الـ Scheduler القديم، لأن CapTable's Vec مخصَّصة في
        // الكومة الخاصة بكل عملية (0x7100_0000_0000) وليست في P4 النواة.
        old.cleanup();
    }
    SCHEDULER = Some(scheduler);
}

/// يبدأ الجدولة فعلياً وينتقل لأول عملية Ready مسجَّلة.
/// # Safety
/// يجب استدعاء init_scheduler أولاً، والجدول يجب أن يحوي عملية جاهزة واحدة على الأقل.
pub unsafe fn start() {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    assert!(
        !sched.processes.is_empty(),
        "cannot start scheduler with zero processes"
    );

    let first_idx = if sched.processes[0].state == ProcessState::Ready {
        0
    } else if let Some(idx) = sched.find_next_ready(0) {
        idx
    } else {
        panic!("cannot start scheduler: no Ready processes");
    };

    sched.current = first_idx;
    sched.processes[first_idx].state = ProcessState::Running;
    let first_ctx: *const Context = &sched.processes[first_idx].context;
    reset_preemption_counter();
    PREEMPTION_ENABLED.store(true, Ordering::Relaxed);
    crate::ALLOCATOR.set_current_heap(&sched.processes[first_idx].heap as *const _);
    crate::gdt::set_rsp0(crate::paging::STACK_VIRT_BASE + crate::process::STACK_SIZE as u64);
    crate::syscall_msr::wrmsr(crate::syscall_msr::IA32_KERNEL_GS_BASE, &raw const crate::syscall_msr::CPU_LOCAL as u64);
    switch_context(&raw mut KERNEL_RETURN, first_ctx, sched.processes[first_idx].page_table_phys);
    PREEMPTION_ENABLED.store(false, Ordering::Relaxed);
}

/// تتنازل العملية الحالية عن التنفيذ طوعًا لصالح التالية الجاهزة في الدور (Round-Robin).
/// # Safety
/// يجب استدعاؤها فقط من داخل سياق عملية فعلية.
pub unsafe fn yield_now() {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    let old_idx = sched.current;

    if let Some(new_idx) = sched.find_next_ready(old_idx) {
        if new_idx == old_idx {
            return;
        }

        if sched.processes[old_idx].state == ProcessState::Running {
            sched.processes[old_idx].state = ProcessState::Ready;
        }
        sched.processes[new_idx].state = ProcessState::Running;
        sched.current = new_idx;

        let old_ctx: *mut Context = &mut sched.processes[old_idx].context;
        let new_ctx: *const Context = &sched.processes[new_idx].context;
        crate::ALLOCATOR.set_current_heap(&sched.processes[new_idx].heap as *const _);
        switch_context(old_ctx, new_ctx, sched.processes[new_idx].page_table_phys);
    } else {
        if sched.processes[old_idx].state == ProcessState::Running {
            return;
        }
        return_to_kernel();
    }
}

/// تُنهي العملية الحالية تنفيذها نهائيًا وتسمح للعمليات الأخرى بالاستمرار (المرحلة 8.1).
/// # Safety
/// تُستدعى من معالج sys_exit (rax=1) ولا تعود أبدًا.
pub unsafe fn exit_current_process() -> ! {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    let current_idx = sched.current;
    sched.processes[current_idx].state = ProcessState::Terminated;

    if let Some(next_idx) = sched.find_next_ready(current_idx) {
        sched.processes[next_idx].state = ProcessState::Running;
        sched.current = next_idx;

        let mut discard = Context { rsp: 0 };
        let new_ctx: *const Context = &sched.processes[next_idx].context;
        crate::ALLOCATOR.set_current_heap(&sched.processes[next_idx].heap as *const _);
        switch_context(&mut discard, new_ctx, sched.processes[next_idx].page_table_phys);
        loop {
            core::arch::asm!("hlt");
        }
    } else {
        // لا توجد أي عملية جاهزة متبقية -- كل العمليات انتهت
        return_to_kernel();
    }
}

/// يحظر العملية الحالية على كائن (Endpoint) محدد، ويُحوّل التنفيذ للعملية الجاهزة التالية (المرحلة 8.2).
/// # Safety
/// تُستدعى من معالج sys_receive عند فراغ الطابور.
pub unsafe fn block_current_process(object: ObjectId) {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    let old_idx = sched.current;
    sched.processes[old_idx].state = ProcessState::Blocked(object);

    if let Some(new_idx) = sched.find_next_ready(old_idx) {
        sched.processes[new_idx].state = ProcessState::Running;
        sched.current = new_idx;

        let old_ctx: *mut Context = &mut sched.processes[old_idx].context;
        let new_ctx: *const Context = &sched.processes[new_idx].context;
        crate::ALLOCATOR.set_current_heap(&sched.processes[new_idx].heap as *const _);
        switch_context(old_ctx, new_ctx, sched.processes[new_idx].page_table_phys);
    } else {
        // لا توجد عملية جاهزة أخرى (حالة انتظار كامل / Deadlock)
        return_to_kernel();
    }
}

/// يُلغي حظر أول عملية تنتظر كائن (Endpoint) محدد (المرحلة 8.2).
/// يُرجع true إن وُجدت عملية وأُلغي حظرها.
pub unsafe fn unblock_first_waiting(object: ObjectId) -> bool {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    for proc in sched.processes.iter_mut() {
        if proc.state == ProcessState::Blocked(object) {
            proc.state = ProcessState::Ready;
            return true;
        }
    }
    false
}

/// يضيف عملية جديدة ديناميكياً للـ Scheduler أثناء عمل النظام (المرحلة 11.1).
pub unsafe fn spawn_process(process: Process) {
    if let Some(sched) = (&mut *(&raw mut SCHEDULER)).as_mut() {
        crate::ALLOCATOR.use_kernel_heap();
        sched.processes.push(process);
    }
}

/// يفحص حالة عملية بالـ PID الخاص بها (المرحلة 11.2).
pub unsafe fn get_process_state(pid: u64) -> Option<ProcessState> {
    let sched = (&*(&raw const SCHEDULER)).as_ref()?;
    for p in &sched.processes {
        if p.pid == pid {
            return Some(p.state);
        }
    }
    None
}

/// يُنهي عملية تابعة بالـ PID الخاص بها (المرحلة 11.2).
pub unsafe fn kill_process(pid: u64) -> bool {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    for p in sched.processes.iter_mut() {
        if p.pid == pid {
            p.state = ProcessState::Terminated;
            return true;
        }
    }
    false
}

/// يُسجّل Endpoint لاستقبال أعطال الذاكرة لعملية معينة (المرحلة 13).
pub unsafe fn set_fault_endpoint(pid: u64, ep: ObjectId) -> bool {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    for p in sched.processes.iter_mut() {
        if p.pid == pid {
            p.fault_endpoint = Some(ep);
            return true;
        }
    }
    false
}

/// يستعلم عن تفاصيل عطل الصفحة الأخير لعملية معينة (المرحلة 13).
pub unsafe fn get_fault_info(pid: u64) -> Option<(u64, u64)> {
    let sched = (&*(&raw const SCHEDULER)).as_ref()?;
    for p in &sched.processes {
        if p.pid == pid {
            return Some((p.fault_addr, p.fault_code));
        }
    }
    None
}

/// يستأنف عملية محظورة بعد معالجة عطل صفحتها (المرحلة 13).
pub unsafe fn resume_process(pid: u64) -> bool {
    let sched = (&mut *(&raw mut SCHEDULER)).as_mut().expect("scheduler not initialized");
    for p in sched.processes.iter_mut() {
        if p.pid == pid {
            p.state = ProcessState::Ready;
            return true;
        }
    }
    false
}

/// يُرجع العنوان الفيزيائي لجدول صفحات عملية معينة (المرحلة 13).
pub unsafe fn get_process_page_table(pid: u64) -> Option<u64> {
    let sched = (&*(&raw const SCHEDULER)).as_ref()?;
    for p in &sched.processes {
        if p.pid == pid {
            return Some(p.page_table_phys);
        }
    }
    None
}

/// يُبطل هرمياً كافة الـ Capabilities المشتقة من cap_id محدد عبر كل العمليات في النظام (المرحلة 18).
pub unsafe fn revoke_capability_descendants(root_cap_id: u64) -> usize {
    let sched = match (&mut *(&raw mut SCHEDULER)).as_mut() {
        Some(s) => s,
        None => return 0,
    };

    crate::ALLOCATOR.use_kernel_heap();
    let mut targets_to_revoke = [0u64; 32];
    targets_to_revoke[0] = root_cap_id;
    let mut targets_len = 1;
    let mut total_revoked = 0;

    let mut idx = 0;
    while idx < targets_len {
        let parent = targets_to_revoke[idx];
        idx += 1;

        for proc in sched.processes.iter_mut() {
            for slot in proc.caps.entries_mut() {
                if let Some(cap) = slot {
                    if cap.parent_id() == Some(parent) {
                        let child_id = cap.cap_id();
                        let mut exists = false;
                        for i in 0..targets_len {
                            if targets_to_revoke[i] == child_id {
                                exists = true;
                                break;
                            }
                        }
                        if !exists && targets_len < targets_to_revoke.len() {
                            targets_to_revoke[targets_len] = child_id;
                            targets_len += 1;
                        }
                    }
                }
            }
        }
    }

    // حذف جميع القدرات المشتقة عبر كافة العمليات
    if targets_len > 1 {
        for proc in sched.processes.iter_mut() {
            for slot in proc.caps.entries_mut() {
                if let Some(cap) = slot {
                    for i in 1..targets_len {
                        if cap.cap_id() == targets_to_revoke[i] {
                            *slot = None;
                            total_revoked += 1;
                            break;
                        }
                    }
                }
            }
        }
    }

    total_revoked
}

/// تُنهي الجدولة بالكامل وتستعيد سياق النواة (kernel_main).
/// # Safety
/// تُستدعى فقط لإنهاء الجدولة والعودة للنواة.
pub unsafe fn return_to_kernel() -> ! {
    let mut discard = Context { rsp: 0 };
    crate::ALLOCATOR.use_kernel_heap();
    crate::gdt::set_rsp0(crate::gdt::kernel_rsp0());
    core::arch::asm!(
        "mov ds, ax",
        "mov es, ax",
        "mov fs, ax",
        "mov gs, ax",
        "mov ss, ax",
        in("ax") crate::gdt::KERNEL_DATA_SEL,
    );
    switch_context(&mut discard, &raw const KERNEL_RETURN, crate::paging::kernel_p4_phys());
    loop {
        core::arch::asm!("hlt");
    }
}
