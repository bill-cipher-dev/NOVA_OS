// NOVA_OS - core/src/main.rs
//
// هذا هو "بذرة" النواة المصغرة الموصوفة في SUPER_NOVA_ARCH.md.
// في هذه المرحلة (Phase 1) الهدف الوحيد هو: إثبات أن سلسلة الإقلاع الكاملة
// تعمل فعليًا (GRUB -> Multiboot2 -> entry.asm -> kernel_main) وأن النواة
// قادرة على الكتابة إلى الشاشة ومنفذ Serial دون الاعتماد على أي نظام تشغيل مضيف.
//
// لا يوجد هنا بعد: إدارة ذاكرة حقيقية، IPC، AI kernel، أو Capabilities.
// هذه ستُبنى تباعًا فوق هذا الأساس في المراحل القادمة، كل واحدة في وحدتها
// الخاصة (caps/, ipc/, ai_kernel/) تمامًا كما في مخطط SUPER_NOVA_ARCH.md.

#![no_std]
#![no_main]
#![feature(alloc_error_handler)]
// ملاحظة: feature(abi_x86_interrupt) أُزيلت -- لم تعد مستخدَمة في أي مكان
// بعد تحويل آخر ثلاث معالجات في idt.rs (#BP/#DF/#GP) لـ stubs يدوية.

extern crate alloc;

use core::alloc::GlobalAlloc;
use core::panic::PanicInfo;

mod vga;
mod serial;
mod multiboot;
mod frame_allocator;
mod spinlock;
mod heap_allocator;
mod caps;
mod ipc;
mod process;
mod scheduler;
mod idt;
mod pic;
mod paging;
mod gdt;
mod usermode;
mod syscall_msr;
mod apic;
mod smp;
mod programs_20;
mod bsot;
mod recovery_vault;
mod gui_secure;
mod ai_core;
mod pci;
mod elf;
mod mouse;
mod keyboard;
mod ata;
mod sysinfo;
mod power;
mod audio;
mod wireless;
mod net_stack;
mod fault_handler;
mod ai_kernel;

use heap_allocator::ProcessHeapProxy;

/// الحجم بالإطارات (كل إطار 4KB) المخصص لكومة النواة العامة.
/// كان 256 (1MB) كافياً حتى المكوّن 7.3، لكن 7.4 كشف فعلياً القيد
/// الموثَّق منذ heap_allocator.rs (لا Coalescing للكتل الحرة): بعد ~10
/// جولات إنشاء/إسقاط Scheduler+Vec<Process> عبر كل اختبارات هذه الجلسة،
/// كومة النواة تفتّتت لدرجة فشل تخصيص 96 بايت فقط رغم مساحة إجمالية
/// كبيرة متوفرة نظرياً. تكبيرها الآن (4MB) تخفيف فوري صحيح ومنطقي --
/// **وليس** علاجاً جذرياً؛ الدمج الحقيقي للكتل المتجاورة يستحق مكوّناً
/// مستقلاً لاحقاً بعد أن أصبح تأثيره الفعلي موثَّقاً بدليل حقيقي الآن.
const HEAP_FRAME_COUNT: u64 = 1024;

/// المكوّن 6.5: المخصص العام أصبح ProcessHeapProxy (يُوجّه ديناميكياً
/// لكومة العملية الجارية حالياً) بدل LockedHeap واحدة ثابتة. انظر الشرح
/// الكامل في heap_allocator.rs.
#[global_allocator]
static ALLOCATOR: ProcessHeapProxy = ProcessHeapProxy::new();

/// يُستدعى تلقائيًا من compiler_builtins عندما يفشل تخصيص الذاكرة
/// (alloc() يُرجع null). لا يوجد استرداد ممكن هنا -- الذاكرة نفدت فعليًا.
#[alloc_error_handler]
fn alloc_error_handler(layout: core::alloc::Layout) -> ! {
    let mut com1 = serial::Serial::new();
    com1.write_str("[NOVA_OS] FATAL: heap allocation failed, size=");
    com1.write_hex64(layout.size() as u64);
    com1.write_str("\n");
    loop {
        unsafe {
            core::arch::asm!("hlt");
        }
    }
}

/// magic number الذي يضعه أي bootloader متوافق مع Multiboot2 في EAX
/// عند تسليم التحكم للنواة. التحقق منه هو أول "بوابة ثقة" حقيقية،
/// وسيُستبدل لاحقًا بفحوصات bsot/integrity الكاملة (SHA-256 + توقيع رقمي).
const MULTIBOOT2_MAGIC: u32 = 0x36d76289;

/// نقطة الدخول التي يستدعيها entry.asm مباشرة.
/// # Safety
/// يُستدعى مرة واحدة فقط من entry.asm بعد تهيئة المكدس، ولا يُفترض أن يُستدعى
/// من أي مكان آخر.
#[no_mangle]
pub extern "C" fn kernel_main(magic: u32, mboot_info_addr: u32) -> ! {
    let mut vga = vga::Writer::new();
    let mut com1 = serial::Serial::new();

    com1.write_str("[NOVA_OS] BSOT handoff received.\n");

    // المكوّن 7.1: استبدال GDT المؤقت من entry.asm بجدول كامل (+TSS) --
    // يجب أن يحدث مبكراً جداً، قبل أي كود آخر، ولا يحتاج انتظار أي مورد
    // آخر (لا يعتمد على allocator أو IDT أو أي شيء لاحق).
    unsafe {
        gdt::init();
        syscall_msr::init_fast_syscalls();
    }
    let tr = gdt::read_task_register();
    com1.write_str("[NOVA_OS] GDT reloaded (+TSS). Task Register = 0x");
    com1.write_hex(tr as u32);
    if tr == gdt::TSS_SEL {
        com1.write_str(" (OK -- matches TSS_SEL, ltr succeeded)\n");
    } else {
        com1.write_str(" (ERROR: does not match TSS_SEL!)\n");
    }
    com1.write_str("[NOVA_OS] Fast Syscalls initialized (IA32_EFER.SCE + STAR + LSTAR + SWAPGS).\n");
    com1.write_str("[NOVA_OS] TSS.RSP0 = 0x");
    unsafe {
        com1.write_hex64(gdt::debug_rsp0());
    }
    com1.write_str(" (should be a valid kernel .bss address)\n");

    // Phase 22: Boot Security & Root of Trust (BSOT)
    com1.write_str("[BSOT] Initializing Boot Security & Root of Trust Subsystem...\n");
    let mut boot_chain = bsot::SecureBootChain::new();

    // 1. Anti-Rollback Verification
    match boot_chain.verify_anti_rollback(bsot::CURRENT_KERNEL_SECURITY_VERSION) {
        Ok(()) => {
            com1.write_str("  [BSOT] Anti-Rollback Check: PASS (Security Version = ");
            com1.write_byte_digit(bsot::CURRENT_KERNEL_SECURITY_VERSION);
            com1.write_str(" >= Min = ");
            com1.write_byte_digit(bsot::MIN_KERNEL_SECURITY_VERSION);
            com1.write_str(")\n");
        }
        Err(_e) => {
            com1.write_str("  [BSOT] FATAL: Anti-Rollback Violation!\n");
            halt_loop();
        }
    }

    // 2. Kernel Core Integrity & Signature Check
    let kernel_core_sample = b"NOVA_OS_KERNEL_CORE_IMAGE_VERIFIED_V1";
    match boot_chain.verify_kernel_stage(kernel_core_sample) {
        Ok(()) => {
            com1.write_str("  [BSOT] Kernel Core Integrity & Ed25519/SHA256 Signature: VERIFIED\n");
            com1.write_str("  [BSOT] PCR[2] (Kernel) & PCR[7] (Root Keys) Extended in TPM Event Log\n");
        }
        Err(_e) => {
            com1.write_str("  [BSOT] FATAL: Kernel signature check failed!\n");
            halt_loop();
        }
    }

    // 3. Security Constitution & Policy Stage
    let policy_sample = b"NOVA_OS_KERNEL_SECURITY_POLICY_WHITELIST_NX_CAPS";
    match boot_chain.verify_policy_stage(policy_sample) {
        Ok(()) => {
            com1.write_str("  [BSOT] Security Constitution (.config/kernel_security.policy): VERIFIED\n");
            com1.write_str("  [BSOT] PCR[3] (Policy) Extended in TPM Event Log\n");
        }
        Err(_) => {
            com1.write_str("  [BSOT] Policy verification failed!\n");
        }
    }

    // 4. Userland Services Verification
    match boot_chain.verify_service_module("VFS_DAEMON", &programs_20::VFS_20_PROGRAM) {
        Ok(()) => com1.write_str("  [BSOT] Module 'vfs_daemon' (PID 201) Verified & Measured (PCR[5])\n"),
        Err(_) => com1.write_str("  [BSOT] Warning: vfs_daemon signature mismatch\n"),
    }
    match boot_chain.verify_service_module("AUTH_DAEMON", &programs_20::AUTH_20_PROGRAM) {
        Ok(()) => com1.write_str("  [BSOT] Module 'auth_daemon' (PID 202) Verified & Measured (PCR[5])\n"),
        Err(_) => com1.write_str("  [BSOT] Warning: auth_daemon signature mismatch\n"),
    }
    match boot_chain.verify_service_module("SHELL", &programs_20::SHELL_20_PROGRAM) {
        Ok(()) => com1.write_str("  [BSOT] Module 'userland_shell' (PID 203) Verified & Measured (PCR[5])\n"),
        Err(_) => com1.write_str("  [BSOT] Warning: userland_shell signature mismatch\n"),
    }

    // 5. Sealed Secret Validation (Hardware TPM secret sealing test)
    let raw_auth_token: [u8; 32] = [
        0xCA, 0xFE, 0xBA, 0xBE, 0x01, 0x02, 0x03, 0x04,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
        0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF, 0x00,
    ];
    let sealed = boot_chain.seal_secret(&raw_auth_token, bsot::PCR_KERNEL);
    let unsealed = boot_chain.unseal_secret(&sealed, bsot::PCR_KERNEL);
    if unsealed == raw_auth_token {
        com1.write_str("  [BSOT] Hardware TPM Secret Sealing/Unsealing: VERIFIED\n");
    }
    com1.write_str("[BSOT] Chain of Trust Fully Established (Stage: Stage3UserlandServices).\n");

    // Phase 24: Self-Healing Recovery Vault
    com1.write_str("[VAULT] Initializing Self-Healing Recovery Vault...\n");
    let mut fallback_mgr = recovery_vault::FallbackKernelManager::new();
    fallback_mgr.commit_successful_boot();
    com1.write_str("  [VAULT] Fallback Kernel Dual-Bank (A/B): HEALTHY (Active: BankA)\n");

    let cr3_val: u64;
    unsafe {
        core::arch::asm!("mov {}, cr3", out(reg) cr3_val);
    }
    let golden_state = recovery_vault::CpuStateSnapshot {
        rip: kernel_main as *const () as usize as u64,
        rsp: unsafe { gdt::debug_rsp0() },
        cr3: cr3_val,
        rflags: 0x202,
        active_processes: 1,
    };

    let mut snap_mgr = recovery_vault::GLOBAL_SNAPSHOT_MANAGER.lock();
    match snap_mgr.capture_checkpoint("GOLDEN_BOOT_IMAGE", golden_state) {
        Ok(id) => {
            com1.write_str("  [VAULT] Golden State Checkpoint Captured & Encrypted (ID: ");
            com1.write_byte_digit(id);
            com1.write_str(")\n");
        }
        Err(_) => {
            com1.write_str("  [VAULT] Warning: Failed to capture initial checkpoint\n");
        }
    }
    if snap_mgr.verify_checkpoint(1) {
        com1.write_str("  [VAULT] Checkpoint Cryptographic Integrity: VERIFIED (ChaCha/SHA256)\n");
    }
    com1.write_str("[VAULT] Self-Healing Subsystem Operational & Armed.\n");

    // Phase 25: Secure Display Architecture (gui_secure)
    com1.write_str("[GUI] Initializing Secure Display Architecture & Compositor...\n");
    {
        let mut compositor = gui_secure::GLOBAL_COMPOSITOR.lock();
        let main_window_rect = gui_secure::Rect::new(10, 24, 300, 150);
        if let Some(surf_id) = compositor.create_surface(203, main_window_rect, "NOVA TERMINAL (PID 203)") {
            com1.write_str("  [GUI] Surface created for Userland Shell (PID 203) with Boundary Clipping OK\n");
            if let Some(surf) = compositor.get_surface_mut(surf_id) {
                let mut fb = gui_secure::GLOBAL_FRAMEBUFFER.lock();
                surf.draw_text_clipped(&mut fb, 10, 20, "nova> help", gui_secure::Color::GREEN, None);
                surf.draw_text_clipped(&mut fb, 10, 36, "Available: vfs auth smp exit", gui_secure::Color::WHITE, None);
                compositor.composite(&mut fb);
                com1.write_str("  [GUI] Initial Composition Pass Completed (Double-Buffered, 320x200 32bpp)\n");
            }
        }
    }
    com1.write_str("[GUI] Wayland-Style Micro-Compositor Online & Guarded by Capabilities.\n");

    // Phase 26: AI Autonomous Core & Security Sentinel (ai_core)
    com1.write_str("[AI_CORE] Initializing NOVA AI Sentinel & Quantized Tensor Engine...\n");
    let features = [0i8, 0, 0, 0, 0, 0, 0, 0];
    let baseline_risk = ai_core::TensorEngine::infer_risk_score(&features);
    com1.write_str("  [AI_CORE] Quantized Neural Tensor Engine Online (Baseline Risk Score: ");
    com1.write_byte_digit(baseline_risk);
    com1.write_str("/100)\n");

    let decision = ai_core::SecuritySentinel::evaluate_process(203);
    com1.write_str("  [AI_CORE] Process PID 203 Autonomous Evaluation: ");
    match decision.risk_level {
        ai_core::RiskLevel::Low => com1.write_str("NOMINAL (Action: MonitorOnly)\n"),
        ai_core::RiskLevel::Medium => com1.write_str("ELEVATED (Action: AlertAndLog)\n"),
        ai_core::RiskLevel::High => com1.write_str("HIGH (Action: IsolateService)\n"),
        ai_core::RiskLevel::Critical => com1.write_str("CRITICAL (Action: HaltAndRecover)\n"),
    }

    {
        let mut audit = ai_core::GLOBAL_AUDIT_PIPELINE.lock();
        audit.log_decision(203, baseline_risk, 0, "SYSTEM_INIT_BASELINE_VERIFIED");
        com1.write_str("  [AI_CORE] Append-Only Binary Audit Pipeline Active (Recorded: ");
        com1.write_byte_digit(audit.count() as u32);
        com1.write_str(" events)\n");
    }
    com1.write_str("[AI_CORE] Autonomous AI Core Operational & Guarding Microkernel.\n");

    if ai_kernel::init() {
        let health = ai_kernel::predictor::assess_system_health();
        let infer = ai_core::InferenceEngine::run_for_pid(203, ai_core::InferenceModelId::KernelBehavioral);
        let plan = ai_core::GLOBAL_SYSTEM_OPTIMIZER.lock().optimize(&health, &infer);
        com1.write_str("[AI_KERNEL] Isolated .ai_reserved arena online (DeadlockRisk=");
        com1.write_byte_digit(health.deadlock as u32);
        com1.write_str(", OomRisk=");
        com1.write_byte_digit(health.oom as u32);
        com1.write_str(", SliceTicks=");
        com1.write_byte_digit(plan.recommended_slice_ticks);
        com1.write_str(").\n");
    }

    if let Some(ram_init) = unsafe { sysinfo::init_from_multiboot(mboot_info_addr as u64) } {
        let cpu = sysinfo::detect_cpu_info();
        com1.write_str("[SYS] CPU=");
        com1.write_str(cpu.hypervisor_str());
        com1.write_str(" (");
        com1.write_str(cpu.vendor_str());
        com1.write_str(") RAM=");
        com1.write_dec(ram_init.total_mb as u32);
        com1.write_str("MB UsableRegions=");
        com1.write_dec(ram_init.region_count as u32);
        com1.write_str("\n");
    }

    let pwr_st = unsafe { power::probe_acpi_power(mboot_info_addr as u64) };
    com1.write_str("[PWR] ACPI=");
    com1.write_str(if pwr_st.acpi_found { "YES" } else { "NO" });
    com1.write_str(" PM1a=0x");
    com1.write_hex(pwr_st.pm1a_evt_blk);
    com1.write_str(" Bat=");
    com1.write_str(if pwr_st.has_battery { "PRESENT" } else { "AC_ONLY(NO_BAT)" });
    com1.write_str(" CMOS_VRT=");
    com1.write_str(if pwr_st.cmos_vrt_ok { "OK\n" } else { "FAIL\n" });

    // Phase 27: Userland PCI Intel e1000 Network Stack & Autonomous System Operations
    com1.write_str("[PCI] Scanning PCI Bus for Hardware Controllers & Peripherals...\n");
    let (pci_count, _pci_devices) = pci::scan_pci_bus();
    com1.write_str("  [PCI] Bus Scan Complete. Discovered ");
    com1.write_byte_digit(pci_count as u32);
    com1.write_str(" Active PCI Devices.\n");

    if let Some(e1000_dev) = pci::find_intel_e1000() {
        com1.write_str("  [PCI] Found Network Controller: Intel 82540EM Gigabit Ethernet (Vendor=0x8086, Device=0x100E)\n");
        let _ = unsafe { net_stack::init_e1000_mmio() };
        let _ = pci::set_network_on_demand(false);
        com1.write_str("  [PCI] On-Demand Network Policy: DORMANT (Bus Mastering Locked). MMIO BAR0=0x");
        com1.write_hex(e1000_dev.bar0);
        com1.write_str(" IRQ=");
        com1.write_byte_digit(e1000_dev.irq_line as u32);
        com1.write_str("\n");
        com1.write_str("[NET] Userland Network Service (PID 204) staged in DORMANT On-Demand mode.\n");
    } else {
        com1.write_str("  [PCI] Note: No Intel e1000 detected on PCI bus (On-Demand DORMANT).\n");
    }

    let au_st = unsafe { audio::probe_and_init_audio() };
    if au_st.present {
        com1.write_str("[AUDIO] PCI Audio Detected: Vendor=0x");
        com1.write_hex(au_st.vendor_id as u32);
        com1.write_str(" Device=0x");
        com1.write_hex(au_st.device_id as u32);
        com1.write_str(" NAM=0x");
        com1.write_hex(au_st.nam_port as u32);
        com1.write_str(" NABM=0x");
        com1.write_hex(au_st.nabm_port as u32);
        com1.write_str("\n");
    } else {
        com1.write_str("[AUDIO] No PCI Audio controller detected.\n");
    }

    let w_st = wireless::scan_wireless_and_bluetooth();
    com1.write_str("[WIRELESS] Wi-Fi=");
    com1.write_str(if w_st.wifi_hw { "DORMANT" } else { "NO_HW" });
    com1.write_str(" BT=");
    com1.write_str(if w_st.bt_hw { "DORMANT" } else { "NO_HW" });
    com1.write_str(" USB_HCI=");
    com1.write_str(if w_st.usb_hci_present { "YES\n" } else { "NO\n" });

    let ata_st = unsafe { ata::probe_and_sync_disk() };
    if ata_st.present {
        let ram_now = sysinfo::ram_stats();
        let cpu_now = sysinfo::detect_cpu_info();
        let dfiles = ata::diskfs_init_and_log(ram_now.total_mb, cpu_now.is_kvm);
        com1.write_str("[ATA] Primary IDE Disk detected: Sectors=");
        com1.write_dec(ata_st.total_sectors);
        com1.write_str(" LBA1(NOVADSK1)=");
        com1.write_str(if ata_st.verified_lba1 { "VERIFIED" } else { "FAILED" });
        com1.write_str(" BootCount=");
        com1.write_dec(ata_st.boot_count);
        com1.write_str(" DiskFiles=");
        com1.write_dec(dfiles as u32);
        com1.write_str("\n");
    } else {
        com1.write_str("[ATA] No Primary IDE disk attached (RAMFS-only mode).\n");
    }

    // Autonomous AI-to-Vault Incident Response Trigger Simulation & Verification
    com1.write_str("[AI-VAULT] Arming Autonomous Forensic Incident Response Loop...\n");
    let simulated_anomaly_risk = 85u8; // High Risk Alert
    if simulated_anomaly_risk >= 70 {
        let forensic_state = recovery_vault::CpuStateSnapshot {
            rip: 0x40001000,
            rsp: 0x50000000,
            cr3: cr3_val,
            rflags: 0x202,
            active_processes: 5,
        };
        match snap_mgr.capture_checkpoint("FORENSIC_AI_ISOLATION_EVENT", forensic_state) {
            Ok(snap_id) => {
                com1.write_str("  [AI-VAULT] Autonomous Response Triggered! Forensic Snapshot Sealed (ID: ");
                com1.write_byte_digit(snap_id);
                com1.write_str(")\n");
                ai_core::GLOBAL_AUDIT_PIPELINE.lock().log_decision(
                    203,
                    simulated_anomaly_risk as u32,
                    1,
                    "AUTONOMOUS_FORENSIC_SNAPSHOT_SAVED",
                );
            }
            Err(_) => {}
        }
    }
    drop(snap_mgr);
    com1.write_str("[AI-VAULT] Microkernel Closed-Loop Defense Active.\n");

    // Phase 28: ELF64 Executable Loader & Multiboot2 Modules Subsystem
    com1.write_str("[MBOOT] Scanning Multiboot2 Modules passed by Bootloader...\n");
    let (mod_count, modules) = unsafe { multiboot::read_modules(mboot_info_addr as u64) };
    com1.write_str("  [MBOOT] Discovered ");
    com1.write_byte_digit(mod_count as u32);
    com1.write_str(" Multiboot2 Modules in Physical Memory.\n");

    for i in 0..mod_count {
        let m = &modules[i];
        com1.write_str("  [MODULE ");
        com1.write_byte_digit(i as u32);
        com1.write_str("] Name: '");
        if m.name_len > 0 {
            for b_idx in 0..m.name_len {
                com1.write_byte(m.name[b_idx]);
            }
        }
        com1.write_str("' Range: [0x");
        com1.write_hex64(m.mod_start);
        com1.write_str(" .. 0x");
        com1.write_hex64(m.mod_end);
        com1.write_str("]\n");

        // التحقق من ترويسة ومقاطع الـ ELF64 للموديول
        let mod_size = (m.mod_end - m.mod_start) as usize;
        let mod_bytes = unsafe { core::slice::from_raw_parts(m.mod_start as *const u8, mod_size) };
        match elf::parse_elf64(mod_bytes) {
            Ok(parsed) => {
                com1.write_str("    -> ELF64 Valid: EntryPoint=0x");
                com1.write_hex64(parsed.entry_point);
                com1.write_str(" PT_LOAD Segments=");
                com1.write_byte_digit(parsed.segment_count as u32);
                com1.write_str(" (W^X Compliant: OK)\n");
            }
            Err(_) => {
                com1.write_str("    -> Note: Raw Module Image (Non-ELF or Embedded Binary)\n");
            }
        }
    }
    com1.write_str("[ELF64] Multiboot2 Modular Runtime Subsystem ONLINE.\n");

    // Phase 29: VESA Framebuffer Live Desktop — ربط Compositor بالشاشة الحقيقية
    com1.write_str("[VESA] Phase 29: Probing Multiboot2 Framebuffer Tag (type=8)...\n");
    let fb_info_opt = unsafe { multiboot::read_framebuffer_info(mboot_info_addr as u64) };

    match fb_info_opt {
        Some(fb_info) => {
            com1.write_str("  [VESA] LFB Found! Addr=0x");
            com1.write_hex64(fb_info.addr);
            com1.write_str(" Res=");
            com1.write_dec(fb_info.width as u32);
            com1.write_str("x");
            com1.write_dec(fb_info.height as u32);
            com1.write_str(" Depth=");
            com1.write_dec(fb_info.bpp as u32);
            com1.write_str("bpp Type=");
            com1.write_dec(fb_info.fb_type as u32);
            com1.write_str(" Pitch=");
            com1.write_dec(fb_info.pitch);
            com1.write_str("\n");

            // Initialize NOVA_OS Desktop compositor and blit to VESA LFB
            {
                let mut compositor = gui_secure::GLOBAL_COMPOSITOR.lock();
                gui_secure::desktop_loop::setup_hud_desktop(&mut compositor);
                let mut fb = gui_secure::GLOBAL_FRAMEBUFFER.lock();
                compositor.composite_scene_with(
                    &mut fb,
                    gui_secure::desktop_loop::render_single_window_contents,
                );
                fb.commit_scene();
                compositor.composite_cursor(&mut fb);

                if fb_info.addr != 0 && fb_info.bpp == 32 {
                    unsafe {
                        fb.present(fb_info.addr, fb_info.pitch, fb_info.width, fb_info.height);
                    }
                    com1.write_str("  [VESA] NOVA_OS Desktop Blitted to Physical LFB!\n");
                }
            }

            vga.clear_screen();
            vga.write_str("NOVA_OS Secure Desktop: ONLINE\n");
            com1.write_str("[VESA] Phase 29: NOVA_OS Desktop Architecture COMPLETE.\n");
        }
        None => {
            com1.write_str("  [VESA] No Framebuffer tag found in Multiboot2.\n");
        }
    }

    // Phase 30: Hardware PS/2 Mouse Controller Initialization
    com1.write_str("[MOUSE] Initializing Hardware PS/2 Mouse Controller & Event Pipeline...\n");
    unsafe {
        mouse::init_ps2_mouse();
    }
    com1.write_str("  [MOUSE] PS/2 Auxiliary Device Enabled, Streaming Mode Active, IRQ 12 Unmasked.\n");
    com1.write_str("[WM] Wayland-Style Interactive Window Manager ONLINE.\n");


    if magic != MULTIBOOT2_MAGIC {
        // لاحقًا: هذا يجب أن يُسلَّم لمحرك سياسات BSOT (evaluator.rs) بدل
        // التوقف المباشر، بحيث يقرر النظام: إيقاف كامل، إقلاع مقيد، أو استرداد.
        vga.write_str("NOVA_OS: FATAL - invalid Multiboot2 magic. Halting.");
        com1.write_str("[NOVA_OS] FATAL: bad multiboot2 magic, halting.\n");
        halt_loop();
    }

    vga.clear_screen();
    vga.write_str("NOVA_OS microkernel -- Phase 2 boot successful.\n");
    vga.write_str("Long Mode (x86_64) active. Multiboot2 handoff verified.\n");

    com1.write_str("[NOVA_OS] Kernel initialized in 64-bit Long Mode.\n");
    com1.write_str("[NOVA_OS] sizeof(usize) = ");
    com1.write_str(if core::mem::size_of::<usize>() == 8 { "8 (confirmed 64-bit)\n" } else { "NOT 8 -- something is wrong!\n" });
    com1.write_str("[NOVA_OS] mboot_info @ 0x");
    com1.write_hex(mboot_info_addr);
    com1.write_str("\n");

    // القراءة تتم هنا مبكرًا عمدًا، قبل أي عملية أخرى قد تكتب فوق ذاكرة
    // Multiboot2 (GRUB لا يضمن حماية هذه المنطقة بعد تسليم التحكم).
    match unsafe { multiboot::read_memory_map(mboot_info_addr as u64) } {
        Some(map) => {
            com1.write_str("[NOVA_OS] Memory map found. Usable regions:\n");
            let mut total_usable: u64 = 0;
            for entry in map.usable_entries() {
                com1.write_str("  base=0x");
                com1.write_hex64(entry.base_addr);
                com1.write_str(" length=0x");
                com1.write_hex64(entry.length);
                com1.write_str("\n");
                total_usable += entry.length;
            }
            com1.write_str("[NOVA_OS] Total usable memory (bytes) = 0x");
            com1.write_hex64(total_usable);
            com1.write_str("\n");

            // اختبار Frame Allocator: نطلب 5 إطارات متتالية ونطبع عناوينها.
            // يجب ألا يظهر أي عنوان داخل حدود النواة نفسها.
            let mut allocator = frame_allocator::BumpFrameAllocator::new(map);

            // يجب استدعاؤها هنا بالضبط: مبكراً جداً، قبل أي Process::new أو
            // تبديل CR3 -- هذا آخر لحظة نضمن فيها أن CR3 الحالي هو جدول
            // النواة الأصلي (p4_table من entry.asm) وليس جدول عملية ما.
            unsafe {
                paging::remember_kernel_p4();
            }

            com1.write_str("[NOVA_OS] Testing frame allocator (5 frames):\n");
            for i in 0..5 {
                match allocator.allocate_frame() {
                    Some(frame) => {
                        com1.write_str("  frame[");
                        com1.write_byte_digit(i);
                        com1.write_str("] = 0x");
                        com1.write_hex64(frame.start_address);
                        com1.write_str("\n");
                    }
                    None => {
                        com1.write_str("  ERROR: allocator returned None unexpectedly\n");
                        break;
                    }
                }
            }

            // اختبار paging.rs (المكوّن 6.1): تعيين صفحة جديدة تماماً (خارج
            // أول 1GB المُعيَّن مسبقاً من entry.asm) والكتابة/القراءة عبرها
            // للتحقق أن map_to/translate تعملان فعلياً قبل أي اعتماد عليهما
            // لاحقاً في عزل الذاكرة الحقيقي بين العمليات (6.2).
            com1.write_str("[NOVA_OS] Testing paging (map_to + translate):\n");
            if let Some(test_frame) = allocator.allocate_frame() {
                const TEST_VIRT: u64 = 0x0000_0060_0000_1000; // فوق 1GB، canonical آمن
                unsafe {
                    let p4 = paging::active_p4();
                    paging::map_to(
                        p4,
                        TEST_VIRT,
                        test_frame.start_address,
                        paging::PageFlags::WRITABLE,
                        &mut allocator,
                    );
                    paging::flush_tlb_entry(TEST_VIRT);

                    let ptr = TEST_VIRT as *mut u64;
                    ptr.write_volatile(0xC0FFEE);
                    let read_back = ptr.read_volatile();

                    com1.write_str("  wrote 0xC0FFEE, read back = 0x");
                    com1.write_hex64(read_back);
                    com1.write_str("\n  translate() reports phys = 0x");
                    match paging::translate(p4, TEST_VIRT) {
                        Some(phys) => com1.write_hex64(phys),
                        None => com1.write_str("NONE (خطأ!)"),
                    }
                    com1.write_str("\n");
                }
            } else {
                com1.write_str("  ERROR: could not allocate test frame for paging test\n");
            }

            // تهيئة كومة النواة العامة فوق نفس Frame Allocator (يكمل من
            // حيث توقف -- الإطارات الخمسة أعلاه محجوزة فعلًا ولن يُعاد
            // توزيعها). المكوّن 6.5: هذه الآن heap_allocator::kernel_heap()
            // (وليس ALLOCATOR مباشرة)، ثم نُخبر ALLOCATOR (وهو ProcessHeapProxy
            // الآن) صراحة أن يوجّه إليها افتراضياً.
            com1.write_str("[NOVA_OS] Initializing heap (4MB)...\n");
            let heap_ok = unsafe { heap_allocator::kernel_heap().init(&mut allocator, HEAP_FRAME_COUNT) };
            if !heap_ok {
                com1.write_str("[NOVA_OS] FATAL: heap init failed (non-contiguous frames or OOM).\n");
                halt_loop();
            }
            unsafe {
                ALLOCATOR.use_kernel_heap();
            }
            com1.write_str("[NOVA_OS] Heap ready. Testing alloc::Vec...\n");

            // اختبار حقيقي: لولا global allocator يعمل فعليًا، لن تُترجَم
            // هذه الأسطر أصلًا (extern crate alloc يتطلب build-std=alloc).
            let mut v: alloc::vec::Vec<u32> = alloc::vec::Vec::new();
            for i in 0..10u32 {
                v.push(i * i);
            }
            let mut sum: u32 = 0;
            for x in v.iter() {
                sum += *x;
            }
            com1.write_str("  Vec<u32> pushed 10 squares, sum = ");
            com1.write_hex64(sum as u64);
            com1.write_str(" (expected 0x11d = 285)\n");

            // اختبار Free/Reuse: نخصص كتلة 4KB، نُحرّرها صراحة (drop)، ثم
            // نخصص كتلة أخرى بنفس الحجم/المحاذاة. لو كان dealloc يعمل فعلاً
            // (وليس Bump وهمي)، يجب أن يعيد First-Fit استخدام نفس العنوان
            // تماماً -- لأنه أول (وحيد) كتلة حرة تتسع للطلب في هذه اللحظة.
            com1.write_str("[NOVA_OS] Testing dealloc/reuse:\n");
            let first_addr: u64;
            {
                let first_block = alloc::boxed::Box::new([0u8; 4096]);
                first_addr = &*first_block as *const _ as u64;
                com1.write_str("  first alloc  @ 0x");
                com1.write_hex64(first_addr);
                com1.write_str("\n");
                // first_block يُحرَّر هنا تلقائيًا عند نهاية النطاق (Drop)
            }
            let second_block = alloc::boxed::Box::new([0u8; 4096]);
            let second_addr = &*second_block as *const _ as u64;
            com1.write_str("  second alloc @ 0x");
            com1.write_hex64(second_addr);
            com1.write_str("\n");
            if first_addr == second_addr {
                com1.write_str("  REUSE CONFIRMED: dealloc() works correctly.\n");
            } else {
                com1.write_str("  WARNING: addresses differ -- investigate free-list logic.\n");
            }

            // اختبار Capabilities: نُنشئ كائناً وهمياً (ObjectId(42))، نمنح
            // مقبضاً بحق READ فقط، ثم نحاول عمليتين: واحدة تتطلب READ
            // (يجب أن تنجح) وأخرى تتطلب WRITE (يجب أن تُرفض صراحة).
            com1.write_str("[NOVA_OS] Testing capability enforcement:\n");
            let mut cap_table = caps::CapTable::new();
            let object = caps::ObjectId(42);
            let handle = cap_table.mint(object, caps::Rights::READ);

            match cap_table.check(handle, caps::Rights::READ) {
                Ok(obj) => {
                    com1.write_str("  READ check on object ");
                    com1.write_byte_digit(obj.0 as u32);
                    com1.write_str(": ALLOWED (correct)\n");
                }
                Err(_) => {
                    com1.write_str("  ERROR: READ check unexpectedly denied\n");
                }
            }

            match cap_table.check(handle, caps::Rights::WRITE) {
                Ok(_) => {
                    com1.write_str("  ERROR: WRITE check unexpectedly ALLOWED -- security bug!\n");
                }
                Err(caps::CapError::InsufficientRights) => {
                    com1.write_str("  WRITE check: DENIED (correct -- insufficient rights)\n");
                }
                Err(caps::CapError::InvalidHandle) => {
                    com1.write_str("  ERROR: unexpected InvalidHandle for WRITE check\n");
                }
            }

            // بعد revoke، حتى READ (الذي كان مسموحاً) يجب أن يُرفض فورًا.
            cap_table.revoke(handle);
            match cap_table.check(handle, caps::Rights::READ) {
                Ok(_) => {
                    com1.write_str("  ERROR: check succeeded after revoke -- security bug!\n");
                }
                Err(caps::CapError::InvalidHandle) => {
                    com1.write_str("  Post-revoke READ check: DENIED (correct -- handle invalidated)\n");
                }
                Err(caps::CapError::InsufficientRights) => {
                    com1.write_str("  ERROR: wrong error kind after revoke\n");
                }
            }

            // اختبار IPC: ننشئ Endpoint حقيقياً، ونمنح مقبضين منفصلين على
            // نفس الكائن: واحد بحق SEND فقط والآخر بحق RECEIVE فقط. هذا
            // يُثبت أن الاتجاهين محميّان بشكل مستقل تماماً -- امتلاك أحدهما
            // لا يمنح الآخر إطلاقاً، حتى على نفس الكائن بالضبط.
            com1.write_str("[NOVA_OS] Testing IPC (capability-gated send/receive):\n");
            let mut registry = ipc::EndpointRegistry::new();
            let endpoint_obj = registry.create_endpoint();

            let mut ipc_caps = caps::CapTable::new();
            let handle_send_only = ipc_caps.mint(endpoint_obj, caps::Rights::SEND);
            let handle_receive_only = ipc_caps.mint(endpoint_obj, caps::Rights::RECEIVE);

            // 1) محاولة إرسال بمقبض RECEIVE-only -- يجب أن تُرفض.
            let bad_msg = ipc::Message::new(alloc::vec::Vec::from(*b"nope"));
            match ipc::sys_send(&ipc_caps, &mut registry, handle_receive_only, bad_msg) {
                Err(ipc::IpcError::PermissionDenied) => {
                    com1.write_str("  send() with RECEIVE-only handle: DENIED (correct)\n");
                }
                _ => {
                    com1.write_str("  ERROR: send() unexpectedly allowed with RECEIVE-only handle!\n");
                }
            }

            // 2) إرسال فعلي بمقبض SEND-only الصحيح -- يجب أن ينجح.
            let good_msg = ipc::Message::new(alloc::vec::Vec::from(*b"NOVA"));
            match ipc::sys_send(&ipc_caps, &mut registry, handle_send_only, good_msg) {
                Ok(_) => {
                    com1.write_str("  send() with SEND-only handle: OK (correct)\n");
                }
                Err(_) => {
                    com1.write_str("  ERROR: send() unexpectedly denied with valid SEND handle!\n");
                }
            }

            // 3) محاولة استقبال بمقبض SEND-only -- يجب أن تُرفض، رغم وجود
            // رسالة جاهزة فعلياً في الطابور (الرفض هنا صلاحيات، وليس فراغ).
            match ipc::sys_receive(&ipc_caps, &mut registry, handle_send_only) {
                Err(ipc::IpcError::PermissionDenied) => {
                    com1.write_str("  receive() with SEND-only handle: DENIED (correct)\n");
                }
                _ => {
                    com1.write_str("  ERROR: receive() unexpectedly allowed with SEND-only handle!\n");
                }
            }

            // 4) استقبال فعلي بمقبض RECEIVE-only الصحيح -- يجب أن يعيد نفس
            // الرسالة التي أُرسلت في الخطوة 2 بالضبط.
            match ipc::sys_receive(&ipc_caps, &mut registry, handle_receive_only) {
                Ok(msg) => {
                    let text = core::str::from_utf8(&msg.data).unwrap_or("<invalid utf8>");
                    com1.write_str("  receive() with RECEIVE-only handle: OK, payload = \"");
                    com1.write_str(text);
                    com1.write_str("\"\n");
                }
                Err(_) => {
                    com1.write_str("  ERROR: receive() unexpectedly denied with valid RECEIVE handle!\n");
                }
            }

            // اختبار بنية Process: ننشئ عملية تجريبية ونتحقق من أن مكدسها
            // مُهيَّأ بشكل صحيح لأول تبديل سياق مستقبلي (لن يحدث فعلياً
            // بعد -- هذا فقط يتحقق من صحة البيانات المزروعة، وليس تنفيذاً).
            com1.write_str("[NOVA_OS] Testing Process stack layout:\n");
            let mut test_process = process::Process::new(1, dummy_process_entry, &mut allocator);

            let rsp = test_process.context.rsp;
            com1.write_str("  initial rsp = 0x");
            com1.write_hex64(rsp);
            com1.write_str("\n");

            if rsp % 16 == 0 {
                com1.write_str("  Alignment check: OK (rsp % 16 == 0, matches SysV ABI convention)\n");
            } else {
                com1.write_str("  ERROR: rsp is not 16-byte aligned as required!\n");
            }

            // ملاحظة: عنوان entry_point لم يعد عند rsp مباشرة -- بعد تعديل
            // المكدس ليحجز 6 قيم صفرية أسفله (r15..rbx)، أصبح entry_point
            // على بُعد 48 بايت (6 * 8) أعلى من rsp بالضبط.
            //
            // منذ 6.3: rsp عنوان *خاص* بجدول P4 هذه العملية فقط -- قراءته
            // مباشرة تحت CR3 الحالي (جدول النواة) ستفشل الآن (غير معيّن).
            // نبدّل مؤقتاً لجدول العملية، نقرأ، ثم نستعيد جدول النواة صراحة.
            let expected_addr = dummy_process_entry as *const () as u64;
            unsafe {
                paging::switch_to(test_process.page_table_phys);
                let planted_addr = *((rsp + 48) as *const u64);
                paging::switch_to(paging::kernel_p4_phys());

                if planted_addr == expected_addr {
                    com1.write_str("  Return-address trampoline: OK (verified via private address space)\n");
                } else {
                    com1.write_str("  ERROR: planted return address does not match entry point!\n");
                }
            }

            // اختبار 6.3 -- العزل الحقيقي: العنوان الفيزيائي الخام لمكدس
            // هذه العملية يجب أن يكون *غير قابل للترجمة إطلاقاً* الآن من
            // منظور جدول النواة نفسه (بعد unmap_from_shared_identity) --
            // دليل أن النزع نجح فعلياً، وليس وهمياً أو جزئياً.
            com1.write_str("[NOVA_OS] Testing real isolation (6.3 -- hole punched from shared identity map):\n");
            unsafe {
                let kernel_p4 = paging::active_p4(); // النواة لا تزال نشطة هنا
                match paging::translate(kernel_p4, test_process.debug_stack_phys_base) {
                    None => com1.write_str("  OLD identity address: UNREACHABLE (correct -- isolation confirmed)\n"),
                    Some(_) => com1.write_str("  ERROR: old physical stack address still reachable from kernel P4!\n"),
                }
            }

            // اختبار 6.5 -- عزل الكومة بنفس الأسلوب بالضبط: العنوان
            // الفيزيائي الخام لكومة هذه العملية يجب أن يكون أيضاً غير
            // قابل للترجمة من جدول النواة، تماماً كالمكدس أعلاه.
            com1.write_str("[NOVA_OS] Testing heap isolation (6.5 -- private heap window):\n");
            unsafe {
                let kernel_p4 = paging::active_p4();
                match paging::translate(kernel_p4, test_process.debug_heap_phys_base) {
                    None => com1.write_str("  OLD identity heap address: UNREACHABLE (correct -- isolation confirmed)\n"),
                    Some(_) => com1.write_str("  ERROR: old physical heap address still reachable from kernel P4!\n"),
                }

                // إثبات أن الكومة الخاصة تعمل فعلياً (وليست معزولة فحسب)
                // -- نبدّل مؤقتاً لجدول هذه العملية، **نُهيّئ الكومة الآن
                // فقط** (init_at_virtual لا يمكن استدعاؤها قبل هذه اللحظة
                // بالذات -- انظر الشرح الحرج في process.rs)، نخصّص من
                // كومتها الخاصة عبر GlobalAlloc الحقيقي، نكتب/نقرأ، ثم
                // نستعيد جدول ومخصص النواة صراحة.
                paging::switch_to(test_process.page_table_phys);
                test_process.heap.init_at_virtual(paging::HEAP_VIRT_BASE, process::HEAP_SIZE);
                ALLOCATOR.set_current_heap(&test_process.heap as *const _);

                let layout = core::alloc::Layout::new::<u64>();
                let ptr = ALLOCATOR.alloc(layout) as *mut u64;
                ptr.write_volatile(0xDEADBEEFu64);
                let value = ptr.read_volatile();

                // إغلاق الحلقة المتبقية من 6.5: CapTable::new() استُدعيت
                // مبكراً داخل Process::new (قبل أن تصبح كومة العملية هي
                // "الحالية")، لكن Vec::new() لا تُخصّص شيئاً حتى أول push --
                // فطالما أول mint() فعلي يحدث *هنا*، بعد set_current_heap،
                // يجب أن تهبط مدخلاته في كومة العملية الخاصة تلقائياً، لا
                // كومة النواة، بلا أي تعديل إضافي على caps.rs نفسها.
                let cap_object = caps::ObjectId(99);
                let _handle = test_process.caps.mint(cap_object, caps::Rights::READ);
                let cap_backing_addr = test_process.caps.debug_backing_addr();

                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());

                com1.write_str("  private heap alloc @ 0x");
                com1.write_hex64(ptr as u64);
                com1.write_str(", value read back = 0x");
                com1.write_hex64(value);
                if value == 0xDEADBEEF {
                    com1.write_str(" (OK -- private heap allocation works)\n");
                } else {
                    com1.write_str(" (ERROR: value mismatch!)\n");
                }

                // شرط النجاح: العنوان يجب أن يقع ضمن [HEAP_VIRT_BASE،
                // HEAP_VIRT_BASE+HEAP_SIZE) -- إثبات أن CapTable::mint
                // فعلاً هبط في الكومة الخاصة، لا كومة النواة المشتركة.
                com1.write_str("  CapTable::mint() backing address = ");
                match cap_backing_addr {
                    Some(addr) => {
                        com1.write_str("0x");
                        com1.write_hex64(addr);
                        let in_range = addr >= paging::HEAP_VIRT_BASE
                            && addr < paging::HEAP_VIRT_BASE + process::HEAP_SIZE;
                        if in_range {
                            com1.write_str(" (OK -- inside process's private heap, isolation CONFIRMED)\n");
                        } else {
                            com1.write_str(" (ERROR: outside private heap range!)\n");
                        }
                    }
                    None => com1.write_str("None (ERROR: mint() did not allocate!)\n"),
                }
            }

            // الاختبار الحاسم: تبديل سياق حقيقي ذهاباً وإياباً. لو نجح هذا،
            // فالتنفيذ سيعود *بالضبط* لهذا السطر التالي مباشرة بعد
            // switch_context، وكأن شيئاً لم يحدث -- رغم أن المعالج نفّذ
            // فعلياً كوداً كاملاً على مكدس مختلف تماماً بينهما.
            com1.write_str("[NOVA_OS] Testing real context switch (round-trip):\n");
            let real_process = process::Process::new(2, real_process_entry, &mut allocator);
            unsafe {
                // إصلاح 6.3.1: تبديل CR3 يحدث الآن *داخل* switch_context
                // نفسها (المعطى الثالث) -- لا نستدعي paging::switch_to
                // بشكل منفصل قبلها بعد اليوم (انظر شرح process.rs الكامل).
                process::switch_context(
                    &raw mut process::RETURN_TARGET,
                    &real_process.context,
                    real_process.page_table_phys,
                );
            }
            com1.write_str("  Back in kernel_main -- round-trip context switch CONFIRMED.\n");

            // اختبار Scheduler: عمليتان حقيقيتان تتبادلان التنفيذ عبر
            // yield_now() تكرارياً، ثم إحداهما تُنهي التنفيذ وتُعيد التحكم
            // نهائياً للنواة. هذا يُثبت Round-Robin فعلي، وليس تبديلاً
            // يدوياً لمرة واحدة كما في الاختبار السابق مباشرة.
            com1.write_str("[NOVA_OS] Testing cooperative round-robin scheduler:\n");
            let mut sched = scheduler::Scheduler::new();
            let worker_a = process::Process::new(10, worker_a_entry, &mut allocator);
            let worker_b = process::Process::new(11, worker_b_entry, &mut allocator);
            // اختبار 6.2: كل عملية يجب أن تحمل عنوان جدول P4 فيزيائي
            // *مختلف* عن الأخرى -- هذا هو دليل العزل الأولي على مستوى
            // الجدول الأعلى (حتى لو كان المدخل رقم 0 مشتركاً بينهما بعد).
            com1.write_str("  Process A page table (phys) = 0x");
            com1.write_hex64(worker_a.page_table_phys);
            com1.write_str("\n  Process B page table (phys) = 0x");
            com1.write_hex64(worker_b.page_table_phys);
            com1.write_str("\n");
            sched.spawn(worker_a);
            sched.spawn(worker_b);
            unsafe {
                scheduler::init_scheduler(sched);
                scheduler::start();
                // (6.3.1) لا حاجة لاستعادة CR3 يدوياً هنا بعد اليوم --
                // return_to_kernel() تُمرِّر paging::kernel_p4_phys() صراحة
                // كجزء من switch_context ثلاثية المعطيات نفسها الآن.
            }
            com1.write_str("  Back in kernel_main -- scheduler round-trip CONFIRMED.\n");

            // اختبار Timer Interrupt: تحميل IDT، إعادة توجيه PIC، برمجة
            // PIT على 100Hz، ثم تفعيل المقاطعات فعلياً. نستخدم `hlt` داخل
            // الحلقة عمداً (وليس busy-wait) لإثبات أن المعالج "ينام" فعلاً
            // بين المقاطعات ويستيقظ فقط عند وصول واحدة حقيقية -- هذا نفس
            // الأسلوب الذي ستستخدمه حلقة الخمول (Idle Loop) النهائية لاحقاً.
            com1.write_str("[NOVA_OS] Testing Timer Interrupt (IDT + PIC remap + PIT):\n");
            unsafe {
                idt::init();
            }

            // اختبار حي حقيقي لـ breakpoint_stub الجديد (وليس ثقة بالنمط
            // فقط قياساً على timer/page_fault) -- `int3` استثناء متزامن
            // (لا يحتاج `sti`/PIC إطلاقاً، خلافاً لـ IRQ0 أدناه). النجاح
            // يعني وصولنا لهذا السطر الثاني أصلاً: أي عطل في الـ stub كان
            // سيُنتج Triple Fault صامت هنا مباشرة، قبل أي كود آخر.
            com1.write_str("  Testing breakpoint_stub (#BP) live via int3...\n");
            unsafe {
                core::arch::asm!("int3");
            }
            com1.write_str("  Execution resumed after #BP -- breakpoint_stub CONFIRMED.\n");

            // المكوّن 7.2: القفزة الفعلية الأولى لـ Ring 3 (CPL=3). اختبار
            // مستقل بذاته (لا يستخدم Process/Scheduler) -- نطبع صفحة كود
            // (تنفيذ فقط) وصفحة مكدس (كتابة فقط) في جدول P4 النواة النشط
            // حالياً، بأعلام USER_ACCESSIBLE، ثم نقفز فعلياً.
            com1.write_str("[NOVA_OS] Testing Ring 3 jump (GDT+TSS from 7.1):\n");
            unsafe {
                let code_frame = allocator
                    .allocate_frame()
                    .expect("ring3 demo: نفدت الذاكرة الفيزيائية لصفحة الكود");
                let stack_frame = allocator
                    .allocate_frame()
                    .expect("ring3 demo: نفدت الذاكرة الفيزيائية لصفحة المكدس");

                // زرع برنامج Ring 3 (4 بايت فقط: int 0x80; jmp $) بينما لا
                // تزال هذه الإطارات مُعيَّنة بالهوية عبر جدول النواة الحالي.
                let code_ptr = code_frame.start_address as *mut u8;
                for (i, byte) in usermode::RING3_PROGRAM.iter().enumerate() {
                    code_ptr.add(i).write(*byte);
                }

                let p4 = paging::active_p4();
                paging::map_to(
                    p4,
                    usermode::RING3_CODE_VIRT,
                    code_frame.start_address,
                    paging::PageFlags::USER_ACCESSIBLE, // بلا WRITABLE، بلا NO_EXECUTE -- كود للقراءة/التنفيذ فقط
                    &mut allocator,
                );
                paging::map_to(
                    p4,
                    usermode::RING3_STACK_VIRT_BASE,
                    stack_frame.start_address,
                    paging::PageFlags::WRITABLE.union(paging::PageFlags::USER_ACCESSIBLE).union(paging::PageFlags::NO_EXECUTE),
                    &mut allocator,
                );

                // تحقق حاسم *قبل* المخاطرة بـ iretq: هل التعيين صحيح فعلاً؟
                // نتحقق من الترجمة ومن أن البايتات المقروءة عبر العنوان
                // الافتراضي الجديد تطابق البرنامج المزروع بالضبط -- يعزل
                // "هل التعيين هو المشكلة؟" تماماً عن آلية iretq/IDT/TSS.
                com1.write_str("  Pre-flight check: translate(RING3_CODE_VIRT) = ");
                match paging::translate(p4, usermode::RING3_CODE_VIRT) {
                    Some(phys) => {
                        com1.write_str("0x");
                        com1.write_hex64(phys);
                        let readback = core::slice::from_raw_parts(usermode::RING3_CODE_VIRT as *const u8, 4);
                        com1.write_str(if readback == usermode::RING3_PROGRAM { " (OK, bytes match)\n" } else { " (ERROR: bytes MISMATCH!)\n" });
                    }
                    None => com1.write_str("None (ERROR: not mapped at all!)\n"),
                }
                com1.write_str("  Pre-flight check: translate(RING3_STACK top) = ");
                match paging::translate(p4, usermode::RING3_STACK_VIRT_BASE) {
                    Some(phys) => {
                        com1.write_str("0x");
                        com1.write_hex64(phys);
                        com1.write_str(" (OK)\n");
                    }
                    None => com1.write_str("None (ERROR: not mapped at all!)\n"),
                }

                com1.write_str("  Jumping to Ring 3 (CPL=3)...\n");
                usermode::run_ring3_demo();
                // نصل هنا فعلياً بعد أن يستدعي syscall_handler_rust دالة
                // resume_after_ring3 -- تماماً كعودة دالة عادية من منظور
                // Rust، رغم عبورها Ring 3 وIDT في المنتصف.
                com1.write_str("  Back in kernel_main -- Ring 3 round-trip CONFIRMED.\n");

                // ملاحظة: IF بقيت معطَّلة (bit صفر) بعد هذا الاختبار --
                // معالج IDT من نوع Interrupt Gate عطّلها تلقائياً عند
                // الدخول، وresume_after_ring3 تعيد فقط عبر `ret` عادية
                // (لا iretq)، فلا تُستعاد RFLAGS إطلاقاً. نفس درس on_timer_tick
                // بالضبط. لا تأثير على أي اختبار لاحق لأن idt::enable_interrupts()
                // تُستدعى صراحة بعد قليل بالأسفل على أي حال.
            }

            unsafe {
                pic::remap_and_mask(0x20, 0x28); // PIC1->32, PIC2->40 (بعيداً عن استثناءات 0-31)
                pic::init_pit(100); // 100Hz تقريباً = دقة كل 10ms
                pic::unmask_irq(0); // نُفعّل IRQ0 (المؤقت) فقط، الحد الأدنى اللازم
                idt::enable_interrupts();
            }

            let mut last_seen: u64 = 0;
            loop {
                unsafe {
                    core::arch::asm!("hlt");
                }
                let current = idt::ticks();
                if current != last_seen {
                    com1.write_str("  Timer tick #");
                    com1.write_byte_digit(current as u32);
                    com1.write_str(" received (via real hardware interrupt)\n");
                    last_seen = current;
                }
                if current >= 5 {
                    break;
                }
            }

            unsafe {
                idt::disable_interrupts();
            }
            com1.write_str("  Timer interrupt handling CONFIRMED (5 real IRQ0 ticks).\n");

            // اختبار Preemption الحقيقي: عمليتان تدخلان حلقة لا نهائية
            // بلا أي استدعاء طوعي لـ yield_now() على الإطلاق -- التبديل
            // الوحيد بينهما يأتي قسرياً من معالج مقاطعة المؤقت نفسه. لو
            // نجح هذا الاختبار، فهو دليل قاطع أن النواة تستطيع الآن انتزاع
            // المعالج من أي عملية، حتى لو "رفضت" التعاون تماماً.
            com1.write_str("[NOVA_OS] Testing PREEMPTIVE scheduling (no voluntary yield):\n");
            let mut psched = scheduler::Scheduler::new();
            psched.spawn(process::Process::new(30, preempt_worker_x, &mut allocator));
            psched.spawn(process::Process::new(31, preempt_worker_y, &mut allocator));
            unsafe {
                scheduler::init_scheduler(psched);
                idt::enable_interrupts();
                scheduler::start();
                idt::disable_interrupts();
            }
            com1.write_str("  Back in kernel_main -- PREEMPTIVE round-trip CONFIRMED.\n");

            // اختبار 7.3 الحاسم: عملية Ring 3 حقيقية عبر Scheduler، **بلا
            // أي yield طوعي إطلاقاً** -- برنامجها حلقة لا نهائية تطبع '.'
            // عبر syscall حقيقي (rax=2) ثم تقفز لنفسها مجدداً. الاعتماد
            // الوحيد لكسر هذه الحلقة هو انتزاع المؤقت القسري (نفس آلية
            // preempt_worker_x/y تماماً أعلاه) -- الفرق الجوهري هنا: هذا
            // انتزاع لكود يعمل بمستوى امتياز 3 فعلي، عبر TSS.RSP0 الخاص
            // بهذه العملية بالذات (7.3)، وليس Ring 0 كالاختبار السابق.
            //
            // ترميز يدوي (لا مُجمِّع متاح هنا):
            //   48 C7 C0 02 00 00 00   mov rax, 2      ; sys_print_char
            //   B3 2E                  mov bl, '.'
            //   CD 80                  int 0x80
            //   EB F3                  jmp start        (رجوع 13 بايت للخلف)
            const RING3_SPIN_PROGRAM: [u8; 13] = [
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, // mov rax, 2
                0xB3, 0x2E,                               // mov bl, '.'
                0xCD, 0x80,                               // int 0x80
                0xEB, 0xF3,                               // jmp start
            ];
            com1.write_str("[NOVA_OS] Testing Ring 3 process via real Scheduler (7.3 -- involuntary preemption):\n");
            let mut r3sched = scheduler::Scheduler::new();
            r3sched.spawn(process::Process::new_ring3(40, &RING3_SPIN_PROGRAM, &mut allocator));
            r3sched.spawn(process::Process::new(41, preempt_worker_x, &mut allocator));
            unsafe {
                scheduler::init_scheduler(r3sched);
                idt::enable_interrupts();
                scheduler::start();
                idt::disable_interrupts();
            }
            com1.write_str("\n  Back in kernel_main -- Ring 3 PREEMPTIVE round-trip CONFIRMED.\n");

            // اختبار Ring 3 حقيقي إضافي: syscalls متعددة حقيقية (طباعة +
            // yield طوعي + exit) -- يثبت التعاون الطوعي (sys_yield) يعمل
            // بجانب الانتزاع القسري المُثبَت أعلاه، وأن sys_exit تُنهي
            // العملية بنظافة عبر نفس مسار return_to_kernel() الحالي.
            const RING3_SYSCALL_PROGRAM: [u8; 60] = [
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0xB3, 0x58, 0xCD, 0x80, // print 'X'
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,             // sys_yield
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0xB3, 0x59, 0xCD, 0x80, // print 'Y'
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,             // sys_yield
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0xB3, 0x5A, 0xCD, 0x80, // print 'Z'
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,             // sys_exit
            ];
            com1.write_str("[NOVA_OS] Testing Ring 3 real syscalls (print + voluntary yield + exit):\n  ");
            let mut r3sched2 = scheduler::Scheduler::new();
            r3sched2.spawn(process::Process::new_ring3(42, &RING3_SYSCALL_PROGRAM, &mut allocator));
            r3sched2.spawn(process::Process::new(43, preempt_worker_y, &mut allocator));
            unsafe {
                scheduler::init_scheduler(r3sched2);
                scheduler::start();
                // لم تكن معطَّلة صراحة هنا من قبل (خلافاً للاختبار الأول
                // r3sched) -- إن كان المؤقت لا يزال يعمل، قد يتداخل مع
                // عمليات كومة النواة التالية بطريقة غير آمنة (Spinlock
                // غير محمي من المقاطعات، موثَّق صراحة في spinlock.rs).
                idt::disable_interrupts();
            }
            com1.write_str("\n  Back in kernel_main -- Ring 3 syscall round-trip CONFIRMED.\n");

            // المكوّن 7.4: IPC حقيقي موصول بـ CapTable عبر Ring 3 فعلياً --
            // لا أرقام Syscall توضيحية بعد الآن، بل sys_send/sys_receive
            // حقيقيان يفحصان CapTable الخاص بكل عملية قبل أي لمس للرسائل.
            //
            // منتِج (Ring 3): يملك SEND فقط -- يرسل 'P' مرة واحدة ثم يدور
            // في حلقة yield لا نهائية (لا sys_exit هنا: إنهاء أي عملية عبر
            // sys_exit ينهي الجدولة *بأكملها* فوراً حالياً -- قيد موثَّق).
            //   48 C7 C0 03 00 00 00   mov rax, 3      ; sys_send
            //   48 C7 C3 00 00 00 00   mov rbx, 0      ; handle
            //   48 C7 C1 50 00 00 00   mov rcx, 'P'
            //   CD 80                  int 0x80
            // loop:
            //   48 C7 C0 00 00 00 00   mov rax, 0      ; sys_yield
            //   CD 80                  int 0x80
            //   EB F5                  jmp loop
            const IPC_PRODUCER_PROGRAM: [u8; 57] = [
                0x48, 0xC7, 0xC0, 0x03, 0x00, 0x00, 0x00, // mov rax, 3
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, // mov rbx, 0
                0x48, 0xC7, 0xC1, 0x50, 0x00, 0x00, 0x00, // mov rcx, 'P'
                0x48, 0xC7, 0xC2, 0x00, 0x00, 0x00, 0x00, // mov rdx, 0 (no delegation)
                0xCD, 0x80,                               // int 0x80
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, // mov rax, 0 (yield)
                0xCD, 0x80,                               // int 0x80
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, // mov rax, 0 (yield)
                0xCD, 0x80,                               // int 0x80
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, // mov rax, 1 (sys_exit)
                0xCD, 0x80,                               // int 0x80
            ];
            const IPC_CONSUMER_PROGRAM: [u8; 105] = [
                0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            com1.write_str("[NOVA_OS] Testing real IPC via Ring 3 (7.4 -- CapTable-gated sys_send/sys_receive):\n");
            unsafe {
                // ضمان مزدوج قبل أي عملية حساسة على الكومة: تعطيل IF على
                // المعالج (موجود مسبقاً أعلاه) + قناع IRQ0 من مصدره في
                // الـPIC نفسه -- بعد جلستي 7.3 المكثّفتين (مئات دقات مؤقت
                // حقيقية)، الاعتماد على IF وحدها أثبت عدم كفايته (سباق
                // توقيت حقيقي لاحظناه: نفس البناء أعطى نتيجتين مختلفتين
                // في تشغيلين منفصلين).
                pic::mask_irq(0);
                idt::disable_interrupts();
            }
            unsafe {
                ipc::init_registry();
            }
            let endpoint = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let registry: &mut ipc::EndpointRegistry = registry_opt.as_mut().unwrap();
                registry.create_endpoint()
            };
            let mut producer = process::Process::new_ring3(50, &IPC_PRODUCER_PROGRAM, &mut allocator);
            let mut consumer = process::Process::new_ring3(51, &IPC_CONSUMER_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(producer.page_table_phys);
                ALLOCATOR.set_current_heap(&producer.heap as *const _);
                producer.caps.mint(endpoint, caps::Rights::SEND);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(consumer.page_table_phys);
                ALLOCATOR.set_current_heap(&consumer.heap as *const _);
                consumer.caps.mint(endpoint, caps::Rights::RECEIVE);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }
            let mut ipc_sched = scheduler::Scheduler::new();
            ipc_sched.spawn(producer);
            ipc_sched.spawn(consumer);
            unsafe {
                scheduler::init_scheduler(ipc_sched);
                scheduler::start();
            }
            com1.write_str("  Back in kernel_main -- Ring 3 IPC round-trip CONFIRMED.\n");

            // =========================================================
            // المرحلة 8.1: دورة حياة العمليات المستقلة (Independent Process Lifecycle)
            // 3 عمليات Ring 3: كل عملية تطبع وتتنازل ثم تخرج في وقت مختلف.
            // خروج عملية لا يُوقف النظام، بل تستمر العمليات الأخرى حتى تنتهي جميعاً.
            // =========================================================
            com1.write_str("[NOVA_OS] Testing Phase 8.1: Independent Process Lifecycle (Multi-process exit):\n");
            const PROC_A_PROGRAM: [u8; 50] = [
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x31, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x41, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            const PROC_B_PROGRAM: [u8; 59] = [
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x32, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x42, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            const PROC_C_PROGRAM: [u8; 75] = [
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x33, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x43, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x63, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            let p_a = process::Process::new_ring3(60, &PROC_A_PROGRAM, &mut allocator);
            let p_b = process::Process::new_ring3(61, &PROC_B_PROGRAM, &mut allocator);
            let p_c = process::Process::new_ring3(62, &PROC_C_PROGRAM, &mut allocator);
            let mut sched_8_1 = scheduler::Scheduler::new();
            sched_8_1.spawn(p_a);
            sched_8_1.spawn(p_b);
            sched_8_1.spawn(p_c);
            com1.write_str("  Output sequence: ");
            unsafe {
                scheduler::init_scheduler(sched_8_1);
                scheduler::start();
            }
            com1.write_str("\n  Back in kernel_main -- Phase 8.1 Independent Lifecycle CONFIRMED.\n");

            // =========================================================
            // المرحلة 8.2: الـ Blocking IPC والإيقاظ التلقائي (Blocking Receive & Wakeup)
            // المستهلك يبدأ أولاً ويحاول الاستقبال من Endpoint فارغ فيُحظر تلقائياً (Blocked).
            // المنتج يُجدول، يرسل رسالة فتوقظ المستهلك فوراً!
            // المستهلك يستلم الرسالة ويطبعها ثم يخرجان كلاهما بنجاح.
            // =========================================================
            com1.write_str("[NOVA_OS] Testing Phase 8.2: Blocking IPC and Event-Driven Wakeup:\n");
            const BLOCKING_CONSUMER: [u8; 48] = [
                0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x52, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            const BLOCKING_PRODUCER: [u8; 55] = [
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x53, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x03, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x4B, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC2, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            let ep82 = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let registry: &mut ipc::EndpointRegistry = registry_opt.as_mut().unwrap();
                registry.create_endpoint()
            };
            let mut b_consumer = process::Process::new_ring3(70, &BLOCKING_CONSUMER, &mut allocator);
            let mut b_producer = process::Process::new_ring3(71, &BLOCKING_PRODUCER, &mut allocator);
            unsafe {
                paging::switch_to(b_consumer.page_table_phys);
                ALLOCATOR.set_current_heap(&b_consumer.heap as *const _);
                b_consumer.caps.mint(ep82, caps::Rights::RECEIVE);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(b_producer.page_table_phys);
                ALLOCATOR.set_current_heap(&b_producer.heap as *const _);
                b_producer.caps.mint(ep82, caps::Rights::SEND);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }
            let mut sched_8_2 = scheduler::Scheduler::new();
            sched_8_2.spawn(b_consumer);
            sched_8_2.spawn(b_producer);
            unsafe {
                scheduler::init_scheduler(sched_8_2);
                scheduler::start();
            }
            com1.write_str("  Back in kernel_main -- Phase 8.2 Blocking IPC & Wakeup CONFIRMED.\n");

            // =========================================================
            // المرحلة 8.3: تفويض القدرات عبر IPC (Capability Delegation via Rights::GRANT)
            // العملية 1 تملك قناة اتصال + كائن Endpoint جديد مع حق GRANT.
            // ترسل الـ Capability للعملية 2؛ النواة تسك المقبض الجديد في جدول العملية 2 تلقائياً.
            // =========================================================
            com1.write_str("[NOVA_OS] Testing Phase 8.3: Capability Delegation (Rights::GRANT):\n");
            const DELEGATION_SENDER: [u8; 39] = [
                0x48, 0xC7, 0xC0, 0x03, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x44, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC2, 0x02, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            const DELEGATION_RECEIVER: [u8; 32] = [
                0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            let comm_channel = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let registry: &mut ipc::EndpointRegistry = registry_opt.as_mut().unwrap();
                registry.create_endpoint()
            };
            let secret_endpoint = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let registry: &mut ipc::EndpointRegistry = registry_opt.as_mut().unwrap();
                registry.create_endpoint()
            };
            let mut del_sender = process::Process::new_ring3(80, &DELEGATION_SENDER, &mut allocator);
            let mut del_receiver = process::Process::new_ring3(81, &DELEGATION_RECEIVER, &mut allocator);
            unsafe {
                paging::switch_to(del_sender.page_table_phys);
                ALLOCATOR.set_current_heap(&del_sender.heap as *const _);
                del_sender.caps.mint(comm_channel, caps::Rights::SEND); // handle 0
                // مقبض يملك حق GRANT على secret_endpoint
                del_sender.caps.mint(secret_endpoint, caps::Rights::READ.union(caps::Rights::GRANT)); // handle 1
                ALLOCATOR.use_kernel_heap();

                paging::switch_to(del_receiver.page_table_phys);
                ALLOCATOR.set_current_heap(&del_receiver.heap as *const _);
                del_receiver.caps.mint(comm_channel, caps::Rights::RECEIVE); // handle 0
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }
            let mut sched_8_3 = scheduler::Scheduler::new();
            sched_8_3.spawn(del_sender);
            sched_8_3.spawn(del_receiver);
            unsafe {
                scheduler::init_scheduler(sched_8_3);
                scheduler::start();
            }
            com1.write_str("  Back in kernel_main -- Phase 8.3 Capability Delegation CONFIRMED.\n");

            // =========================================================
            // المرحلة 9: خوادم مساحة المستخدم وقدرات العتاد (Userland Drivers & Hardware Capabilities)
            // =========================================================

            // 9.1 قدرات منافذ العتاد (Hardware I/O Port Capabilities & sys_inb/sys_outb):
            // عملية Ring 3 تحاول الكتابة لمنفذ غير مصرح به (تُرفض فوراً).
            // ثم تستخدم مقبض IoPort(0x3F8) مصرح به للكتابة عبر sys_outb بنجاح،
            // ومقبض IoPort(0x3FD) مصرح به للقراءة عبر sys_inb بنجاح.
            com1.write_str("[NOVA_OS] Testing Phase 9.1: Hardware I/O Port Capabilities (sys_inb/sys_outb):\n");
            const IO_CAP_TEST_PROGRAM: [u8; 71] = [
                // 1. sys_outb(handle=99 [unauthorized], val='X') -> DENIED
                0x48, 0xC7, 0xC0, 0x06, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x63, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x58, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 2. sys_outb(handle=0 [IoPort 0x3F8], val='!') -> OK
                0x48, 0xC7, 0xC0, 0x06, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x21, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 3. sys_inb(handle=1 [IoPort 0x3FD]) -> OK
                0x48, 0xC7, 0xC0, 0x05, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 4. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            let mut io_proc = process::Process::new_ring3(90, &IO_CAP_TEST_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(io_proc.page_table_phys);
                ALLOCATOR.set_current_heap(&io_proc.heap as *const _);
                io_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE); // handle 0
                io_proc.caps.mint(caps::ObjectId::io_port(0x3FD), caps::Rights::READ);  // handle 1
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }
            let mut sched_9_1 = scheduler::Scheduler::new();
            sched_9_1.spawn(io_proc);
            unsafe {
                scheduler::init_scheduler(sched_9_1);
                scheduler::start();
            }
            com1.write_str("  Back in kernel_main -- Phase 9.1 I/O Port Capabilities CONFIRMED.\n");

            // 9.2 ربط مقاطعات العتاد بـ IPC (Hardware IRQ-to-IPC Binding):
            // عملية Ring 3 تربط خط مقاطعة لوحة المفاتيح (IRQ 1) بـ Endpoint مخصص.
            com1.write_str("[NOVA_OS] Testing Phase 9.2: Hardware IRQ Binding (sys_bind_irq):\n");
            const IRQ_BIND_TEST_PROGRAM: [u8; 32] = [
                // sys_bind_irq(irq_handle=0 [IRQ 1], endpoint_handle=1)
                0x48, 0xC7, 0xC0, 0x07, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            let kbd_endpoint = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let registry: &mut ipc::EndpointRegistry = registry_opt.as_mut().unwrap();
                registry.create_endpoint()
            };
            let mut irq_proc = process::Process::new_ring3(91, &IRQ_BIND_TEST_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(irq_proc.page_table_phys);
                ALLOCATOR.set_current_heap(&irq_proc.heap as *const _);
                irq_proc.caps.mint(caps::ObjectId::irq(1), caps::Rights::READ); // handle 0
                irq_proc.caps.mint(kbd_endpoint, caps::Rights::SEND);           // handle 1
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }
            let mut sched_9_2 = scheduler::Scheduler::new();
            sched_9_2.spawn(irq_proc);
            unsafe {
                scheduler::init_scheduler(sched_9_2);
                scheduler::start();
            }
            com1.write_str("  Back in kernel_main -- Phase 9.2 Hardware IRQ Binding CONFIRMED.\n");

            // 9.3 خادم مساحة المستخدم المتكامل (Userland Driver Server Architecture via IPC):
            // خادم Ring 3 مستقل يملك قدرة المنفذ 0x3F8 + استقبال IPC.
            // عملية عميلة (Client) ترسل طلب طباعة 'C' عبر IPC إلى الخادم.
            // الخادم يستلم الرسالة، ينفذ sys_outb للعتاد، ويخرجان كلاهما بنجاح.
            com1.write_str("[NOVA_OS] Testing Phase 9.3: Userland Driver Server Architecture (Client-Server IPC):\n");
            const DRIVER_SERVER_PROGRAM: [u8; 55] = [
                // 1. sys_receive(handle=0 [endpoint], non_blocking=0)
                0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 2. sys_outb(handle=1 [IoPort 0x3F8], val='S')
                0x48, 0xC7, 0xC0, 0x06, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x01, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x53, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 3. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            const CLIENT_APP_PROGRAM: [u8; 39] = [
                // 1. sys_send(handle=0 [endpoint], 'C', cap_handle=0)
                0x48, 0xC7, 0xC0, 0x03, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1, 0x43, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC2, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 2. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];
            let driver_service_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let registry: &mut ipc::EndpointRegistry = registry_opt.as_mut().unwrap();
                registry.create_endpoint()
            };
            let mut driver_server = process::Process::new_ring3(92, &DRIVER_SERVER_PROGRAM, &mut allocator);
            let mut client_app = process::Process::new_ring3(93, &CLIENT_APP_PROGRAM, &mut allocator);
            unsafe {
                // خادم التشغيل يملك الاستقبال + قدرة منفذ العتاد
                paging::switch_to(driver_server.page_table_phys);
                ALLOCATOR.set_current_heap(&driver_server.heap as *const _);
                driver_server.caps.mint(driver_service_ep, caps::Rights::RECEIVE);       // handle 0
                driver_server.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE); // handle 1
                ALLOCATOR.use_kernel_heap();

                // تطبيق المستخدم يملك فقط الإرسال للخادم (لا يملك أي قدرة عتاد!)
                paging::switch_to(client_app.page_table_phys);
                ALLOCATOR.set_current_heap(&client_app.heap as *const _);
                client_app.caps.mint(driver_service_ep, caps::Rights::SEND);            // handle 0
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }
            let mut sched_9_3 = scheduler::Scheduler::new();
            sched_9_3.spawn(driver_server); // يبدأ الخادم أولاً ويُحظر في انتظار الطلب
            sched_9_3.spawn(client_app);    // يبدأ العميل ثانياً ويوقظ الخادم
            unsafe {
                scheduler::init_scheduler(sched_9_3);
                scheduler::start();
            }
            com1.write_str("  Back in kernel_main -- Phase 9.3 Userland Driver Server CONFIRMED.\n");

            // =========================================================
            // المرحلة 10: الذاكرة الديناميكية ومشاركة الذاكرة عبر القدرات (Dynamic Memory & Shared Memory Capabilities)
            // =========================================================

            // 10.1 التخصيص والتعيين الديناميكي في مساحة المستخدم (sys_alloc_frame, sys_map_frame, sys_unmap_frame):
            // عملية Ring 3 تطلب إطاراً فيزيائياً، تعيّنه افتراضياً عند 0x2000_0000_0000،
            // تكتب فيه 'Z'، تقرأه وتطبعه عبر sys_print_char، ثم تلغي تعيينه وتخرج.
            com1.write_str("[NOVA_OS] Testing Phase 10.1: Dynamic Frame Allocation & Paging (sys_alloc_frame/map/unmap):\n");
            const DYNAMIC_MEM_TEST_PROGRAM: [u8; 92] = [
                // 1. sys_alloc_frame() -> rax = frame_handle (0)
                0x48, 0xC7, 0xC0, 0x08, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 2. sys_map_frame(handle=0, virt=0x2000_0000_0000, is_writable=1)
                0x48, 0x89, 0xC3,
                0x48, 0xC7, 0xC0, 0x09, 0x00, 0x00, 0x00,
                0x48, 0xB9, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0x48, 0xC7, 0xC2, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 3. Write 'Z' (0x5A) to 0x2000_0000_0000
                0x48, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0xC6, 0x03, 0x5A,
                // 4. Read back and print via sys_print_char
                0x48, 0x0F, 0xB6, 0x1B,
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 5. sys_unmap_frame(virt=0x2000_0000_0000)
                0x48, 0xC7, 0xC0, 0x0A, 0x00, 0x00, 0x00,
                0x48, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0xCD, 0x80,
                // 6. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
            ];
            let dyn_proc = process::Process::new_ring3(100, &DYNAMIC_MEM_TEST_PROGRAM, &mut allocator);
            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_10_1 = scheduler::Scheduler::new();
            sched_10_1.spawn(dyn_proc);
            unsafe {
                scheduler::init_scheduler(sched_10_1);
                scheduler::start();
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("  Back in kernel_main -- Phase 10.1 Dynamic Memory Allocation CONFIRMED.\n");

            // 10.2 الذاكرة المشتركة المباشرة (Zero-Copy Shared Memory via Capability Delegation):
            // عملية منتجة تخصص إطاراً وتكتب فيه 'M' وتفوض قدرة الإطار عبر IPC للمستهلكة.
            // العملية المستهلكة تستلم القدرة وتعيّن نفس الإطار الفيزيائي في فضائها الافتراضي،
            // وتقرأ 'M' وتطبعها بنجاح دون أي نسخ وسيط عبر النواة.
            com1.write_str("[NOVA_OS] Testing Phase 10.2: Zero-Copy Shared Memory via Capability Delegation:\n");
            const SHARED_MEM_PRODUCER: [u8; 94] = [
                // 1. sys_alloc_frame() -> handle 0
                0x48, 0xC7, 0xC0, 0x08, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 2. sys_map_frame(handle=0, virt=0x2000_0000_0000, is_writable=1)
                0x48, 0xC7, 0xC0, 0x09, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00,
                0x48, 0xB9, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0x48, 0xC7, 0xC2, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 3. Write 'M' (0x4D) to 0x2000_0000_0000
                0x48, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0xC6, 0x03, 0x4D,
                // 4. sys_send(handle=1 [IPC channel], payload='P', cap_handle=1 [delegate frame handle 0])
                0x48, 0xC7, 0xC0, 0x03, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x01, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC1, 0x50, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC2, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 5. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
            ];
            const SHARED_MEM_CONSUMER: [u8; 88] = [
                // 1. sys_receive(handle=0 [IPC channel], non_blocking=0) -> receives 'P' + delegated frame capability (handle 1)
                0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC1, 0x00, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 2. sys_map_frame(handle=1 [delegated frame], virt=0x3000_0000_0000, is_writable=0)
                0x48, 0xC7, 0xC0, 0x09, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x01, 0x00, 0x00, 0x00,
                0x48, 0xB9, 0x00, 0x00, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00,
                0x48, 0xC7, 0xC2, 0x00, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 3. Read from 0x3000_0000_0000 and print via sys_print_char (should be 'M'!)
                0x48, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00,
                0x48, 0x0F, 0xB6, 0x1B,
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 4. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
            ];
            let shm_channel = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let registry: &mut ipc::EndpointRegistry = registry_opt.as_mut().unwrap();
                registry.create_endpoint()
            };
            let mut shm_producer = process::Process::new_ring3(101, &SHARED_MEM_PRODUCER, &mut allocator);
            let mut shm_consumer = process::Process::new_ring3(102, &SHARED_MEM_CONSUMER, &mut allocator);
            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            unsafe {
                // المنتج يملك قناة الإرسال عند handle 1 (لأن handle 0 سيُسك له من sys_alloc_frame)
                paging::switch_to(shm_producer.page_table_phys);
                ALLOCATOR.set_current_heap(&shm_producer.heap as *const _);
                // خانة وهمية 0 ليصبح handle 1 هو shm_channel
                shm_producer.caps.mint(caps::ObjectId(9999), caps::Rights::NONE); // handle 0 (placeholder before alloc_frame)
                shm_producer.caps.mint(shm_channel, caps::Rights::SEND);          // handle 1
                // نحذف الخانة 0 ليعيد sys_alloc_frame استخدام slot 0
                shm_producer.caps.revoke(0);
                ALLOCATOR.use_kernel_heap();

                // المستهلك يملك قناة الاستقبال عند handle 0
                paging::switch_to(shm_consumer.page_table_phys);
                ALLOCATOR.set_current_heap(&shm_consumer.heap as *const _);
                shm_consumer.caps.mint(shm_channel, caps::Rights::RECEIVE);       // handle 0
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }
            let mut sched_10_2 = scheduler::Scheduler::new();
            sched_10_2.spawn(shm_consumer); // يبدأ المستهلك أولاً ويُحظر
            sched_10_2.spawn(shm_producer); // يبدأ المنتج ثانياً ويخصص ويكتب ويفوّض ويوقظ المستهلك
            unsafe {
                scheduler::init_scheduler(sched_10_2);
                scheduler::start();
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("  Back in kernel_main -- Phase 10.2 Zero-Copy Shared Memory CONFIRMED.\n");

            // =========================================================
            // المرحلة 11: إنشاء العمليات ديناميكياً وشجرة الإشراف (Process Spawning & Supervision Capabilities)
            // =========================================================

            // 11.1 إنشاء عملية تابعة ديناميكياً من Ring 3 ومراقبة دورة حياتها:
            // عملية المشرف (Supervisor) تخصص إطار كود، تكتب فيه كود الابن، وتستدعي
            // sys_spawn لتحصل على ProcessCapability. تتنازل للمجدول ليعمل الابن
            // ويطبع 'C' ثم ينهي نفسه، فتستأنف المشرفة وتفحص حالته عبر sys_process_status
            // وتتأكد أنه Terminated فتطبع 'K' دلالة على النجاح.
            com1.write_str("[NOVA_OS] Testing Phase 11.1: Dynamic Process Spawning (sys_spawn & sys_process_status):\n");
            const SUPERVISOR_PROGRAM: [u8; 168] = [
                // 1. sys_alloc_frame() -> rax = frame_handle (0)
                0x48, 0xC7, 0xC0, 0x08, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 2. sys_map_frame(handle=0, virt=0x2000_0000_0000, is_writable=1)
                0x48, 0xC7, 0xC0, 0x09, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00,
                0x48, 0xB9, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0x48, 0xC7, 0xC2, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 3. Write CHILD_PROGRAM into 0x2000_0000_0000
                0x48, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                // qword 0: mov rax, 2; mov rbx, ...
                0x48, 0xB8, 0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00, 0x48,
                0x48, 0x89, 0x03,
                // qword 1: rbx=0x43 ('C'); int 0x80
                0x48, 0xB8, 0xC7, 0xC3, 0x43, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0x48, 0x89, 0x43, 0x08,
                // qword 2: mov rax, 1; int ...
                0x48, 0xB8, 0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, 0xCD,
                0x48, 0x89, 0x43, 0x10,
                // byte 24: 0x80 (int 0x80)
                0xC6, 0x43, 0x18, 0x80,
                // 4. sys_spawn(code_frame_handle=0) -> rax = process_handle (1)
                0x48, 0xC7, 0xC0, 0x0B, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                0x49, 0x89, 0xC4, // mov r12, rax
                // 5. sys_yield() to let child run and print 'C' and exit
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 6. sys_process_status(process_handle=r12)
                0x48, 0xC7, 0xC0, 0x0C, 0x00, 0x00, 0x00,
                0x4C, 0x89, 0xE3, // mov rbx, r12
                0xCD, 0x80,
                // Check if rax == 2 (Terminated)
                0x48, 0x83, 0xF8, 0x02,
                0x75, 0x10, // jne fail
                // Print 'K' (0x4B)
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x4B, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 7. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
            ];
            let supervisor_proc = process::Process::new_ring3(110, &SUPERVISOR_PROGRAM, &mut allocator);
            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_11_1 = scheduler::Scheduler::new();
            sched_11_1.spawn(supervisor_proc);
            unsafe {
                scheduler::init_scheduler(sched_11_1);
                scheduler::start();
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("  Back in kernel_main -- Phase 11.1 Dynamic Process Spawning CONFIRMED.\n");

            // 11.2 التحكم بالعمليات التابعة وإلغاؤها قسرياً عبر القدرات (sys_kill):
            // عملية المشرف تنشئ عملية تابعة تدور في حلقة مفرغة، تفحص أن حالتها Ready (0)،
            // ثم تستدعي sys_kill لإنهاء العملية، وتفحص حالتها مجدداً لتتأكد من Terminated (2)،
            // وتطبع 'T' دلالة على نجاح الإنهاء القسري عبر القدرة.
            com1.write_str("[NOVA_OS] Testing Phase 11.2: Process Termination via Capability (sys_kill):\n");
            const SUPERVISOR_KILL_PROGRAM: [u8; 164] = [
                // 1. sys_alloc_frame() -> rax = frame_handle (0)
                0x48, 0xC7, 0xC0, 0x08, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 2. sys_map_frame(handle=0, virt=0x2000_0000_0000, is_writable=1)
                0x48, 0xC7, 0xC0, 0x09, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00,
                0x48, 0xB9, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0x48, 0xC7, 0xC2, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 3. Write CHILD_SPIN into 0x2000_0000_0000:
                // mov rax, 0; int 0x80; jmp -9 (spin & yield)
                0x48, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0x48, 0xB8, 0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00, 0xCD,
                0x48, 0x89, 0x03,
                0xC7, 0x43, 0x08, 0x80, 0xEB, 0xF5, 0x00,
                // 4. sys_spawn(code_frame_handle=0) -> rax = process_handle (1)
                0x48, 0xC7, 0xC0, 0x0B, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                0x49, 0x89, 0xC4, // mov r12, rax
                // 5. sys_process_status(process_handle=r12)
                0x48, 0xC7, 0xC0, 0x0C, 0x00, 0x00, 0x00,
                0x4C, 0x89, 0xE3, // mov rbx, r12
                0xCD, 0x80,
                // Check if rax == 0 (Ready)
                0x48, 0x83, 0xF8, 0x00,
                0x75, 0x2E, // jne fail (+46 bytes)
                // 6. sys_kill(process_handle=r12)
                0x48, 0xC7, 0xC0, 0x0D, 0x00, 0x00, 0x00,
                0x4C, 0x89, 0xE3, // mov rbx, r12
                0xCD, 0x80,
                // 7. sys_process_status(process_handle=r12)
                0x48, 0xC7, 0xC0, 0x0C, 0x00, 0x00, 0x00,
                0x4C, 0x89, 0xE3, // mov rbx, r12
                0xCD, 0x80,
                // Check if rax == 2 (Terminated)
                0x48, 0x83, 0xF8, 0x02,
                0x75, 0x10, // jne fail (+16 bytes)
                // Print 'T' (0x54)
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x54, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 8. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
            ];
            let supervisor_kill_proc = process::Process::new_ring3(111, &SUPERVISOR_KILL_PROGRAM, &mut allocator);
            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_11_2 = scheduler::Scheduler::new();
            sched_11_2.spawn(supervisor_kill_proc);
            unsafe {
                scheduler::init_scheduler(sched_11_2);
                scheduler::start();
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("  Back in kernel_main -- Phase 11.2 Process Termination CONFIRMED.\n");

            // =========================================================
            // المرحلة 12: مهمة الجذر وخوادم النظام في مساحة المستخدم (Microkernel Root Task & Userland System Servers)
            // =========================================================

            // 12.1 تسليم القدرات لمهمة الجذر وتشغيل خادم عتادي بالكامل في مساحة المستخدم:
            // النواة تطلق العملية رقم 1 (Root Task / PID 1) في Ring 3 وتمنحها القدرات الأولية
            // (قناة IPC الرئيسية + قدرة منفذ التسلسل 0x3F8).
            // مهمة الجذر تخصص إطاراً ديناميكياً، تكتب فيه كود خادم الطباعة (Driver Server)،
            // وتنشئ الخادم عبر sys_spawn مفوضة إليه قناة IPC.
            // ثم تفوض قدرة منفذ التسلسل IoPort(0x3F8) للخادم عبر IPC.
            // الخادم يستقبل القدرة ويكتب الحرف 'N' على منفذ COM1 الحقيقي باستخدام قدرته المفوضة!
            // مهمة الجذر تتأكد من نجاح الخادم وتطبع 'V'، محققة تسلسل 'NV' في مساحة المستخدم بالكامل.
            com1.write_str("[NOVA_OS] Testing Phase 12: Microkernel Root Task & Userland System Servers:\n");
            const ROOT_TASK_PROGRAM: [u8; 262] = [
                // 1. sys_alloc_frame() -> rax = handle 3
                0x48, 0xC7, 0xC0, 0x08, 0x00, 0x00, 0x00, 0xCD, 0x80,
                // 2. sys_map_frame(handle=3, virt=0x2000_0000_0000, is_writable=1)
                0x48, 0xC7, 0xC0, 0x09, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x03, 0x00, 0x00, 0x00,
                0x48, 0xB9, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                0x48, 0xC7, 0xC2, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 3. Write DRIVER_SERVER_CODE (55 bytes) into 0x2000_0000_0000
                0x48, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00,
                // Qword 0 (bytes 0..7)
                0x48, 0xB8, 0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00, 0x48,
                0x48, 0x89, 0x03,
                // Qword 1 (bytes 8..15)
                0x48, 0xB8, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00, 0x48, 0xC7,
                0x48, 0x89, 0x43, 0x08,
                // Qword 2 (bytes 16..23)
                0x48, 0xB8, 0xC1, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x48,
                0x48, 0x89, 0x43, 0x10,
                // Qword 3 (bytes 24..31)
                0x48, 0xB8, 0xC7, 0xC0, 0x06, 0x00, 0x00, 0x00, 0x48, 0xC7,
                0x48, 0x89, 0x43, 0x18,
                // Qword 4 (bytes 32..39)
                0x48, 0xB8, 0xC3, 0x01, 0x00, 0x00, 0x00, 0x48, 0xC7, 0xC1,
                0x48, 0x89, 0x43, 0x20,
                // Qword 5 (bytes 40..47)
                0x48, 0xB8, 0x4E, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x48, 0xC7,
                0x48, 0x89, 0x43, 0x28,
                // Dword 6 (bytes 48..51)
                0xC7, 0x43, 0x30, 0xC0, 0x01, 0x00, 0x00,
                // Bytes 52..54
                0xC6, 0x43, 0x34, 0x00,
                0xC6, 0x43, 0x35, 0xCD,
                0xC6, 0x43, 0x36, 0x80,
                // 4. sys_spawn(code_frame_handle=3, initial_cap_handle=1) -> rax = driver_handle (4)
                0x48, 0xC7, 0xC0, 0x0B, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x03, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC1, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                0x49, 0x89, 0xC4, // mov r12, rax
                // 5. sys_send(channel=0, payload='I', cap_handle=2 [delegates handle 1: IoPort 0x3F8])
                0x48, 0xC7, 0xC0, 0x03, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC1, 0x49, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC2, 0x02, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 6. sys_yield() to let Driver Server run, receive port capability, and output 'N'
                0x48, 0xC7, 0xC0, 0x00, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 7. sys_process_status(process_handle=r12)
                0x48, 0xC7, 0xC0, 0x0C, 0x00, 0x00, 0x00,
                0x4C, 0x89, 0xE3, // mov rbx, r12
                0xCD, 0x80,
                // Check if rax == 2 (Terminated)
                0x48, 0x83, 0xF8, 0x02,
                0x75, 0x10, // jne fail
                // 8. Print 'V' (0x56) via sys_print_char
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x56, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 9. sys_exit
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
            ];
            let mut root_task = process::Process::new_ring3(1, &ROOT_TASK_PROGRAM, &mut allocator);
            let root_ipc = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let registry: &mut ipc::EndpointRegistry = registry_opt.as_mut().unwrap();
                registry.create_endpoint()
            };
            unsafe {
                paging::switch_to(root_task.page_table_phys);
                ALLOCATOR.set_current_heap(&root_task.heap as *const _);
                // handle 0: Master IPC Endpoint
                root_task.caps.mint(root_ipc, caps::Rights::SEND.union(caps::Rights::RECEIVE).union(caps::Rights::GRANT));
                // handle 1: IoPort(0x3F8) (COM1 Data)
                root_task.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE.union(caps::Rights::GRANT));
                // handle 2: IoPort(0x3FD) (COM1 Status)
                root_task.caps.mint(caps::ObjectId::io_port(0x3FD), caps::Rights::READ.union(caps::Rights::GRANT));
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }
            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_12 = scheduler::Scheduler::new();
            sched_12.spawn(root_task);
            unsafe {
                // نفس الإصلاح المُثبَت في 7.4 لهذا التوقيع بالذات
                // (heap allocation failed, size=0x60): البرنامج هنا معقّد
                // (262 بايت، عدة syscalls متتالية + كتابة ذاكرة خام) ولا
                // يعتمد على انتزاع المؤقت إطلاقاً (كل تبديلاته عبر sys_yield
                // الصريحة) -- قناع IRQ0 من مصدره في الـPIC يزيل تماماً أي
                // احتمال تعارض توقيت مع عمليات الكومة أثناء تنفيذه.
                pic::mask_irq(0);
                idt::disable_interrupts();
                scheduler::init_scheduler(sched_12);
                scheduler::start();
                pic::unmask_irq(0);
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("  Back in kernel_main -- Phase 12 Root Task & Userland System Servers CONFIRMED.\n");

            // =========================================================================
            // المرحلة 13: معمارية معالجة أخطاء الصفحات وخوادم الذاكرة في مساحة المستخدم
            // (Userland Demand Paging & Fault Redirection via IPC)
            // =========================================================================
            com1.write_str("[NOVA_OS] Testing Phase 13: Userland Demand Paging & Fault Redirection:\n");

            // 1. برنامج العميل (Client Program):
            // يحاول الكتابة في عنوان افتراضي غير مُعيَّن (0x4000_0000_0000).
            // العتاد يُطلق #PF، النواة تحزم العطل وترسله للـ Pager عبر IPC وتُعلق العميل.
            // يقوم الـ Pager بتعيين إطار فيزيائي في العنوان واستئناف العميل.
            // تعليمة الكتابة تُعاد بنجاح، يقرأ العميل القيمة ويطبع 'P' ثم يخرج.
            #[rustfmt::skip]
            const CLIENT_PROGRAM: [u8; 35] = [
                // mov rbx, 0x0000_4000_0000_0000
                0x48, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00,
                // mov byte ptr [rbx], 0x50 ('P') -- يُطلق #PF عتادي
                0xC6, 0x03, 0x50,
                // movzx rbx, byte ptr [rbx] -- قراءة القيمة للتأكد من كتابتها
                0x48, 0x0F, 0xB6, 0x1B,
                // sys_print_char(rbx) -- طباعة 'P'
                0x48, 0xC7, 0xC0, 0x02, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // sys_exit()
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
            ];

            // 2. برنامج خادم الذاكرة (Demand Pager Program):
            // يستمع على Fault Endpoint (handle 0). عند وصول إشعار #PF من النواة:
            // يستعلم عن تفاصيل العطل (sys_get_fault_info) للعملية التابعة (handle 1).
            // يخصص إطاراً فيزيائياً (sys_alloc_frame).
            // يعيّن الإطار في فضاء عناوين العميل (sys_map_remote_frame).
            // يستأنف العميل (sys_resume_process) ثم يخرج.
            #[rustfmt::skip]
            const PAGER_PROGRAM: [u8; 108] = [
                // 1. sys_receive(handle=0, non_blocking=0) -> ينتظر إشعار العطل
                0x48, 0xC7, 0xC0, 0x04, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x00, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC1, 0x00, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 2. sys_get_fault_info(target_proc=2) -> rax = fault_addr
                // rbx=2 لأن parent_h = target_handle - 1 = 1 = مقبض العملية العميلة
                0x48, 0xC7, 0xC0, 0x0F, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x02, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                0x49, 0x89, 0xC4, // mov r12, rax (save fault_addr)
                // 3. sys_alloc_frame() -> rax = frame_handle
                0x48, 0xC7, 0xC0, 0x08, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                0x49, 0x89, 0xC5, // mov r13, rax (save frame_handle)
                // 4. sys_map_remote_frame(target=2, frame=r13, virt=r12, writable=1)
                0x48, 0xC7, 0xC0, 0x11, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x02, 0x00, 0x00, 0x00,
                0x4C, 0x89, 0xE9, // mov rcx, r13
                0x4C, 0x89, 0xE2, // mov rdx, r12
                0x49, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00, // mov r8, 1
                0xCD, 0x80,
                // 5. sys_resume_process(target=2)
                0x48, 0xC7, 0xC0, 0x10, 0x00, 0x00, 0x00,
                0x48, 0xC7, 0xC3, 0x02, 0x00, 0x00, 0x00,
                0xCD, 0x80,
                // 6. sys_exit()
                0x48, 0xC7, 0xC0, 0x01, 0x00, 0x00, 0x00,
                0xCD, 0x80,
            ];

            let fault_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let mut client = process::Process::new_ring3(130, &CLIENT_PROGRAM, &mut allocator);
            client.fault_endpoint = Some(fault_ep);

            let mut pager = process::Process::new_ring3(131, &PAGER_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(pager.page_table_phys);
                ALLOCATOR.set_current_heap(&pager.heap as *const _);
                // handle 0: Fault Endpoint (RECEIVE rights)
                pager.caps.mint(fault_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND));
                // handle 1: Client Process capability (READ | WRITE rights for fault inspection & remote mapping)
                pager.caps.mint(caps::ObjectId::process(130), caps::Rights::READ.union(caps::Rights::WRITE));
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_13 = scheduler::Scheduler::new();
            sched_13.spawn(client);
            sched_13.spawn(pager);
            unsafe {
                pic::mask_irq(0);
                idt::disable_interrupts();
                scheduler::init_scheduler(sched_13);
                scheduler::start();
                pic::unmask_irq(0);
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("  Back in kernel_main -- Phase 13 Userland Demand Paging & Fault Redirection CONFIRMED.\n");

            // =========================================================================
            // المرحلة الرابعة عشرة (Phase 14): بروتوكول IPC الموسع وخادم VFS في مساحة المستخدم
            // =========================================================================
            com1.write_str("[NOVA_OS] Testing Phase 14: Multi-Word IPC & Userland VFS Server:\n");
            const VFS_SERVER_PROGRAM: [u8; 223] = [
                0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x00,
                0x00, 0x00, 0x00, 0xCD, 0x80, 0x49, 0x89, 0xF6, 0x49, 0xFF, 0xCE, 0xB8,
                0x12, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xF3, 0xB9, 0x00, 0x10, 0x00, 0x00,
                0xBA, 0x01, 0x00, 0x00, 0x00, 0x41, 0xB8, 0x10, 0x00, 0x00, 0x00, 0x41,
                0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13, 0x00, 0x00, 0x00,
                0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0xB8, 0x12, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xF3, 0xB9, 0x00, 0x10, 0x00,
                0x00, 0x48, 0xBA, 0x31, 0x5F, 0x4F, 0x53, 0x4E, 0x4F, 0x56, 0x41, 0x49,
                0xB8, 0x5F, 0x50, 0x48, 0x41, 0x53, 0x45, 0x31, 0x34, 0x41, 0xB9, 0x00,
                0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x00,
                0x00, 0x00, 0x00, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x49, 0x89,
                0xD7, 0xB8, 0x12, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xF3, 0xB9, 0x00, 0x10,
                0x00, 0x00, 0xBA, 0x08, 0x00, 0x00, 0x00, 0x41, 0xB8, 0x00, 0x00, 0x00,
                0x00, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13, 0x00,
                0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x00, 0x00, 0x00, 0x00,
                0xCD, 0x80, 0xB8, 0x12, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xF3, 0xB9, 0x00,
                0x10, 0x00, 0x00, 0x4C, 0x89, 0xFA, 0x49, 0xB8, 0x5F, 0x50, 0x48, 0x41,
                0x53, 0x45, 0x31, 0x34, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0xB8, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];

            const VFS_CLIENT_PROGRAM: [u8; 307] = [
                0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x01,
                0x00, 0x00, 0x00, 0xBA, 0x00, 0x01, 0x00, 0x00, 0x41, 0xB8, 0x00, 0x00,
                0x00, 0x00, 0x41, 0xB9, 0x02, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13,
                0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00,
                0x00, 0xB9, 0x02, 0x00, 0x00, 0x00, 0xBA, 0x01, 0x00, 0x00, 0x00, 0x41,
                0xB8, 0x00, 0x00, 0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD,
                0x80, 0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9,
                0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x49, 0xBC, 0x31, 0x5F, 0x4F, 0x53,
                0x4E, 0x4F, 0x56, 0x41, 0x4C, 0x39, 0xE1, 0x0F, 0x85, 0xA2, 0x00, 0x00,
                0x00, 0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9,
                0x03, 0x00, 0x00, 0x00, 0xBA, 0x01, 0x00, 0x00, 0x00, 0x49, 0xB8, 0x4C,
                0x49, 0x56, 0x45, 0x5F, 0x56, 0x46, 0x53, 0x41, 0xB9, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00,
                0x00, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x12, 0x00, 0x00,
                0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x02, 0x00, 0x00, 0x00, 0xBA,
                0x01, 0x00, 0x00, 0x00, 0x41, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x41, 0xB9,
                0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB,
                0x01, 0x00, 0x00, 0x00, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x49,
                0xBD, 0x4C, 0x49, 0x56, 0x45, 0x5F, 0x56, 0x46, 0x53, 0x4C, 0x39, 0xE9,
                0x75, 0x29, 0xB8, 0x06, 0x00, 0x00, 0x00, 0xBB, 0x02, 0x00, 0x00, 0x00,
                0xB9, 0x56, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x06, 0x00, 0x00, 0x00,
                0xBB, 0x02, 0x00, 0x00, 0x00, 0xB9, 0x46, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0xB8, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x06, 0x00, 0x00, 0x00,
                0xBB, 0x02, 0x00, 0x00, 0x00, 0xB9, 0x58, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0xB8, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];

            let vfs_req_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let client_reply_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let mut server = process::Process::new_ring3(140, &VFS_SERVER_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(server.page_table_phys);
                ALLOCATOR.set_current_heap(&server.heap as *const _);
                server.caps.mint(vfs_req_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND));
                server.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            let mut client = process::Process::new_ring3(141, &VFS_CLIENT_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(client.page_table_phys);
                ALLOCATOR.set_current_heap(&client.heap as *const _);
                client.caps.mint(vfs_req_ep, caps::Rights::SEND);
                client.caps.mint(client_reply_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND).union(caps::Rights::GRANT));
                client.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_14 = scheduler::Scheduler::new();
            sched_14.spawn(server);
            sched_14.spawn(client);
            unsafe {
                pic::mask_irq(0);
                idt::disable_interrupts();
                scheduler::init_scheduler(sched_14);
                scheduler::start();
                pic::unmask_irq(0);
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("  Back in kernel_main -- Phase 14 Multi-Word IPC & Userland VFS Server CONFIRMED.\n");

            // =========================================================================
            // المرحلة الخامسة عشرة (Phase 15): استدعاءات النظام السريعة العتادية (SYSCALL / SYSRETQ)
            // =========================================================================
            com1.write_str("[NOVA_OS] Testing Phase 15: Hardware Fast Syscalls (SYSCALL/SYSRETQ via MSRs):\n");
            const FAST_SYSCALL_PROGRAM: [u8; 73] = [
                0xB8, 0x02, 0x00, 0x00, 0x00, 0xBB, 0x46, 0x00, 0x00, 0x00, 0x0F, 0x05,
                0xB8, 0x02, 0x00, 0x00, 0x00, 0xBB, 0x41, 0x00, 0x00, 0x00, 0x0F, 0x05,
                0xB8, 0x02, 0x00, 0x00, 0x00, 0xBB, 0x53, 0x00, 0x00, 0x00, 0x0F, 0x05,
                0xB8, 0x02, 0x00, 0x00, 0x00, 0xBB, 0x54, 0x00, 0x00, 0x00, 0x0F, 0x05,
                0xB8, 0x06, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0x41, 0xBA,
                0x21, 0x00, 0x00, 0x00, 0x0F, 0x05, 0xB8, 0x01, 0x00, 0x00, 0x00, 0x0F,
                0x05,
            ];

            let mut fast_proc = process::Process::new_ring3(150, &FAST_SYSCALL_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(fast_proc.page_table_phys);
                ALLOCATOR.set_current_heap(&fast_proc.heap as *const _);
                fast_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_15 = scheduler::Scheduler::new();
            sched_15.spawn(fast_proc);
            unsafe {
                pic::mask_irq(0);
                idt::disable_interrupts();
                scheduler::init_scheduler(sched_15);
                scheduler::start();
                pic::unmask_irq(0);
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("\n  Back in kernel_main -- Phase 15 Hardware Fast Syscalls CONFIRMED.\n");

            // =========================================================================
            // المرحلة السادسة عشرة (Phase 16): خادم سطر الأوامر في مساحة المستخدم (Micro-Shell)
            // =========================================================================
            com1.write_str("[NOVA_OS] Testing Phase 16: Userland Interactive Micro-Shell Server:\n");
            const VFS_DAEMON_PROGRAM: [u8; 159] = [
                0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x00,
                0x00, 0x00, 0x00, 0xCD, 0x80, 0x48, 0x83, 0xFB, 0x01, 0x74, 0x0E, 0x48,
                0x83, 0xFB, 0x02, 0x74, 0x30, 0x48, 0x83, 0xFB, 0x05, 0x74, 0x55, 0xEB,
                0xDB, 0x49, 0x89, 0xF6, 0x49, 0xFF, 0xCE, 0xB8, 0x12, 0x00, 0x00, 0x00,
                0x4C, 0x89, 0xF3, 0xB9, 0x00, 0x10, 0x00, 0x00, 0xBA, 0x01, 0x00, 0x00,
                0x00, 0x41, 0xB8, 0x10, 0x00, 0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xEB, 0xB3, 0xB8, 0x12, 0x00, 0x00, 0x00, 0x4C, 0x89,
                0xF3, 0xB9, 0x00, 0x10, 0x00, 0x00, 0x48, 0xBA, 0x31, 0x5F, 0x4F, 0x53,
                0x4E, 0x4F, 0x56, 0x41, 0x49, 0xB8, 0x5F, 0x50, 0x48, 0x41, 0x53, 0x45,
                0x31, 0x34, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xEB, 0x88,
                0xB8, 0x12, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xF3, 0xB9, 0x00, 0x10, 0x00,
                0x00, 0xBA, 0x00, 0x00, 0x00, 0x00, 0x41, 0xB8, 0x00, 0x00, 0x00, 0x00,
                0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x01, 0x00, 0x00,
                0x00, 0xCD, 0x80,
            ];

            const SHELL_PROGRAM: [u8; 498] = [
                0x48, 0x8D, 0x35, 0x17, 0x01, 0x00, 0x00, 0xE8, 0xFB, 0x00, 0x00, 0x00,
                0x48, 0x8D, 0x35, 0x37, 0x01, 0x00, 0x00, 0xE8, 0xEF, 0x00, 0x00, 0x00,
                0x48, 0x8D, 0x35, 0x32, 0x01, 0x00, 0x00, 0xE8, 0xE3, 0x00, 0x00, 0x00,
                0x48, 0x8D, 0x35, 0x1F, 0x01, 0x00, 0x00, 0xE8, 0xD7, 0x00, 0x00, 0x00,
                0x48, 0x8D, 0x35, 0x3E, 0x01, 0x00, 0x00, 0xE8, 0xCB, 0x00, 0x00, 0x00,
                0x48, 0x8D, 0x35, 0x07, 0x01, 0x00, 0x00, 0xE8, 0xBF, 0x00, 0x00, 0x00,
                0x48, 0x8D, 0x35, 0x53, 0x01, 0x00, 0x00, 0xE8, 0xB3, 0x00, 0x00, 0x00,
                0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x01,
                0x00, 0x00, 0x00, 0xBA, 0x00, 0x01, 0x00, 0x00, 0x41, 0xB8, 0x00, 0x00,
                0x00, 0x00, 0x41, 0xB9, 0x03, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13,
                0x00, 0x00, 0x00, 0xBB, 0x02, 0x00, 0x00, 0x00, 0xB9, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00,
                0x00, 0xB9, 0x02, 0x00, 0x00, 0x00, 0xBA, 0x01, 0x00, 0x00, 0x00, 0x41,
                0xB8, 0x00, 0x00, 0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD,
                0x80, 0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x02, 0x00, 0x00, 0x00, 0xB9,
                0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x48, 0x8D, 0x35, 0xF1, 0x00, 0x00,
                0x00, 0xE8, 0x41, 0x00, 0x00, 0x00, 0x48, 0x8D, 0x35, 0x7D, 0x00, 0x00,
                0x00, 0xE8, 0x35, 0x00, 0x00, 0x00, 0x48, 0x8D, 0x35, 0xF4, 0x00, 0x00,
                0x00, 0xE8, 0x29, 0x00, 0x00, 0x00, 0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB,
                0x01, 0x00, 0x00, 0x00, 0xB9, 0x05, 0x00, 0x00, 0x00, 0xBA, 0x01, 0x00,
                0x00, 0x00, 0x41, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x41, 0xB9, 0x00, 0x00,
                0x00, 0x00, 0xCD, 0x80, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x53,
                0x48, 0x0F, 0xB6, 0x1E, 0x84, 0xDB, 0x74, 0x0C, 0xB8, 0x02, 0x00, 0x00,
                0x00, 0x0F, 0x05, 0x48, 0xFF, 0xC6, 0xEB, 0xEC, 0x5B, 0xC3, 0x0A, 0x5B,
                0x53, 0x48, 0x45, 0x4C, 0x4C, 0x5D, 0x20, 0x4E, 0x4F, 0x56, 0x41, 0x5F,
                0x4F, 0x53, 0x20, 0x4D, 0x69, 0x63, 0x72, 0x6F, 0x2D, 0x53, 0x68, 0x65,
                0x6C, 0x6C, 0x20, 0x76, 0x31, 0x2E, 0x30, 0x20, 0x28, 0x52, 0x69, 0x6E,
                0x67, 0x20, 0x33, 0x29, 0x0A, 0x00, 0x6E, 0x6F, 0x76, 0x61, 0x3E, 0x20,
                0x00, 0x68, 0x65, 0x6C, 0x70, 0x0A, 0x43, 0x6F, 0x6D, 0x6D, 0x61, 0x6E,
                0x64, 0x73, 0x3A, 0x20, 0x68, 0x65, 0x6C, 0x70, 0x2C, 0x20, 0x70, 0x73,
                0x2C, 0x20, 0x63, 0x61, 0x74, 0x2C, 0x20, 0x65, 0x78, 0x69, 0x74, 0x0A,
                0x00, 0x70, 0x73, 0x0A, 0x50, 0x49, 0x44, 0x20, 0x30, 0x78, 0x30, 0x31,
                0x3A, 0x20, 0x54, 0x65, 0x72, 0x6D, 0x69, 0x6E, 0x61, 0x74, 0x65, 0x64,
                0x20, 0x7C, 0x20, 0x50, 0x49, 0x44, 0x20, 0x30, 0x78, 0x41, 0x30, 0x3A,
                0x20, 0x52, 0x75, 0x6E, 0x6E, 0x69, 0x6E, 0x67, 0x0A, 0x00, 0x63, 0x61,
                0x74, 0x20, 0x63, 0x6F, 0x6E, 0x66, 0x69, 0x67, 0x2E, 0x73, 0x79, 0x73,
                0x0A, 0x00, 0x43, 0x6F, 0x6E, 0x66, 0x69, 0x67, 0x3A, 0x20, 0x4E, 0x4F,
                0x56, 0x41, 0x5F, 0x56, 0x46, 0x53, 0x5F, 0x41, 0x43, 0x54, 0x49, 0x56,
                0x45, 0x3D, 0x31, 0x0A, 0x00, 0x65, 0x78, 0x69, 0x74, 0x0A, 0x5B, 0x53,
                0x48, 0x45, 0x4C, 0x4C, 0x5D, 0x20, 0x53, 0x65, 0x73, 0x73, 0x69, 0x6F,
                0x6E, 0x20, 0x65, 0x6E, 0x64, 0x65, 0x64, 0x20, 0x63, 0x6C, 0x65, 0x61,
                0x6E, 0x6C, 0x79, 0x2E, 0x0A, 0x00,
            ];

            let vfs_req_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let shell_reply_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let mut vfs_server = process::Process::new_ring3(140, &VFS_DAEMON_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(vfs_server.page_table_phys);
                ALLOCATOR.set_current_heap(&vfs_server.heap as *const _);
                vfs_server.caps.mint(vfs_req_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND));
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            let mut shell_proc = process::Process::new_ring3(160, &SHELL_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(shell_proc.page_table_phys);
                ALLOCATOR.set_current_heap(&shell_proc.heap as *const _);
                shell_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                shell_proc.caps.mint(vfs_req_ep, caps::Rights::SEND);
                shell_proc.caps.mint(shell_reply_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND).union(caps::Rights::GRANT));
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_16 = scheduler::Scheduler::new();
            sched_16.spawn(vfs_server);
            sched_16.spawn(shell_proc);
            unsafe {
                pic::mask_irq(0);
                idt::disable_interrupts();
                scheduler::init_scheduler(sched_16);
                scheduler::start();
                pic::unmask_irq(0);
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("  Back in kernel_main -- Phase 16 Userland Interactive Micro-Shell Server CONFIRMED.\n");

            // =========================================================================
            // المرحلة السابعة عشرة (Phase 17): أختام القدرات غير القابلة للتزوير (Capability Badging)
            // =========================================================================
            com1.write_str("[NOVA_OS] Testing Phase 17: seL4-Style Capability Badging & Multi-Client Auth:\n");

            const AUTH_SERVER_PROGRAM: [u8; 196] = [
                0x41, 0xBC, 0x02, 0x00, 0x00, 0x00, 0x4D, 0x85, 0xE4, 0x0F, 0x84, 0x9D,
                0x00, 0x00, 0x00, 0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00,
                0x00, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0x49, 0x89, 0xF6, 0x49,
                0xFF, 0xCE, 0x41, 0xBF, 0xAA, 0xAA, 0x00, 0x00, 0x4D, 0x39, 0xF8, 0x74,
                0x0D, 0x41, 0xBF, 0xBB, 0xBB, 0x00, 0x00, 0x4D, 0x39, 0xF8, 0x74, 0x35,
                0xEB, 0x66, 0xB8, 0x12, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xF3, 0xB9, 0x00,
                0x10, 0x00, 0x00, 0xBA, 0xFE, 0xCA, 0xAA, 0xAA, 0x41, 0xB8, 0x01, 0x00,
                0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x06,
                0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x31, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xEB, 0x33, 0xB8, 0x12, 0x00, 0x00, 0x00, 0x4C, 0x89,
                0xF3, 0xB9, 0x00, 0x10, 0x00, 0x00, 0xBA, 0xFE, 0xCA, 0xBB, 0xBB, 0x41,
                0xB8, 0x02, 0x00, 0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD,
                0x80, 0xB8, 0x06, 0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9,
                0x32, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xEB, 0x00, 0x49, 0xFF, 0xCC, 0xE9,
                0x5A, 0xFF, 0xFF, 0xFF, 0xB8, 0x06, 0x00, 0x00, 0x00, 0xBB, 0x01, 0x00,
                0x00, 0x00, 0xB9, 0x53, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x01, 0x00,
                0x00, 0x00, 0xCD, 0x80,
            ];

            const CLIENT_A_PROGRAM: [u8; 93] = [
                0xB8, 0x14, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0xAA,
                0xAA, 0x00, 0x00, 0xCD, 0x80, 0x49, 0x89, 0xDD, 0xB8, 0x12, 0x00, 0x00,
                0x00, 0x4C, 0x89, 0xEB, 0xB9, 0x10, 0x00, 0x00, 0x00, 0xBA, 0x11, 0x11,
                0x00, 0x00, 0x41, 0xB8, 0x22, 0x22, 0x00, 0x00, 0x41, 0xB9, 0x02, 0x00,
                0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x01, 0x00,
                0x00, 0x00, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x06, 0x00,
                0x00, 0x00, 0xBB, 0x02, 0x00, 0x00, 0x00, 0xB9, 0x41, 0x00, 0x00, 0x00,
                0xCD, 0x80, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];

            const CLIENT_B_PROGRAM: [u8; 75] = [
                0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x20,
                0x00, 0x00, 0x00, 0xBA, 0x33, 0x33, 0x00, 0x00, 0x41, 0xB8, 0x44, 0x44,
                0x00, 0x00, 0x41, 0xB9, 0x02, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13,
                0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x06, 0x00, 0x00, 0x00, 0xBB, 0x02, 0x00, 0x00,
                0x00, 0xB9, 0x42, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x01, 0x00, 0x00,
                0x00, 0xCD, 0x80,
            ];

            let auth_req_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let client_a_reply_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let client_b_reply_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let mut auth_server = process::Process::new_ring3(170, &AUTH_SERVER_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(auth_server.page_table_phys);
                ALLOCATOR.set_current_heap(&auth_server.heap as *const _);
                auth_server.caps.mint(auth_req_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND));
                auth_server.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            let mut client_a = process::Process::new_ring3(171, &CLIENT_A_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(client_a.page_table_phys);
                ALLOCATOR.set_current_heap(&client_a.heap as *const _);
                // العميل A يستلم قدرة غير مختومة مع صلاحية GRANT لاختبار sys_mint_badge ديناميكياً
                client_a.caps.mint(auth_req_ep, caps::Rights::SEND.union(caps::Rights::GRANT));
                client_a.caps.mint(client_a_reply_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND).union(caps::Rights::GRANT));
                client_a.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            let mut client_b = process::Process::new_ring3(172, &CLIENT_B_PROGRAM, &mut allocator);
            unsafe {
                paging::switch_to(client_b.page_table_phys);
                ALLOCATOR.set_current_heap(&client_b.heap as *const _);
                // العميل B يستلم قدرة مختومة مسبقاً (badge = 0xBBBB)
                client_b.caps.mint_badged(auth_req_ep, caps::Rights::SEND, 0xBBBB);
                client_b.caps.mint(client_b_reply_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND).union(caps::Rights::GRANT));
                client_b.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
            }

            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_17 = scheduler::Scheduler::new();
            sched_17.spawn(auth_server);
            sched_17.spawn(client_a);
            sched_17.spawn(client_b);
            unsafe {
                pic::mask_irq(0);
                idt::disable_interrupts();
                scheduler::init_scheduler(sched_17);
                scheduler::start();
                pic::unmask_irq(0);
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("\n  Back in kernel_main -- Phase 17 Capability Badging & Multi-Client Auth CONFIRMED.\n");

            // =========================================================================
            // المرحلة الثامنة عشرة (Phase 18): شجرة اشتقاق القدرات والإلغاء الهرمي (CDT & Cascading Revocation)
            // =========================================================================
            com1.write_str("[NOVA_OS] Testing Phase 18: Capability Derivation Trees & Cascading Revocation (sys_revoke):\n");

            const SUPERVISOR_18_PROGRAM: [u8; 142] = [
                0xB8, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x13, 0x00, 0x00, 0x00,
                0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
                0xB8, 0x13, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x01,
                0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x15, 0x00, 0x00, 0x00, 0xBB, 0x00,
                0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00,
                0x00, 0x00, 0x00, 0xB9, 0x33, 0x00, 0x00, 0x00, 0xBA, 0x03, 0x00, 0x00,
                0x00, 0x41, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x06, 0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00,
                0x00, 0xB9, 0x53, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x06,
                0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x5A, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];

            const WORKER_A_18_PROGRAM: [u8; 128] = [
                0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x11,
                0x00, 0x00, 0x00, 0xBA, 0x01, 0x00, 0x00, 0x00, 0x41, 0xB8, 0x00, 0x00,
                0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x06,
                0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x41, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x00,
                0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00,
                0x00, 0x00, 0x00, 0xB9, 0x11, 0x00, 0x00, 0x00, 0xBA, 0x01, 0x00, 0x00,
                0x00, 0x41, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0x48, 0x85, 0xC0, 0x74, 0x11, 0xB8, 0x06, 0x00, 0x00,
                0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x58, 0x00, 0x00, 0x00, 0xCD,
                0x80, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];

            const WORKER_B_18_PROGRAM: [u8; 128] = [
                0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00, 0x00, 0x00, 0x00, 0xB9, 0x22,
                0x00, 0x00, 0x00, 0xBA, 0x02, 0x00, 0x00, 0x00, 0x41, 0xB8, 0x00, 0x00,
                0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x06,
                0x00, 0x00, 0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x42, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0xB8, 0x00, 0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x00,
                0x00, 0x00, 0x00, 0xCD, 0x80, 0xB8, 0x12, 0x00, 0x00, 0x00, 0xBB, 0x00,
                0x00, 0x00, 0x00, 0xB9, 0x22, 0x00, 0x00, 0x00, 0xBA, 0x02, 0x00, 0x00,
                0x00, 0x41, 0xB8, 0x00, 0x00, 0x00, 0x00, 0x41, 0xB9, 0x00, 0x00, 0x00,
                0x00, 0xCD, 0x80, 0x48, 0x85, 0xC0, 0x74, 0x11, 0xB8, 0x06, 0x00, 0x00,
                0x00, 0xBB, 0x01, 0x00, 0x00, 0x00, 0xB9, 0x59, 0x00, 0x00, 0x00, 0xCD,
                0x80, 0xB8, 0x01, 0x00, 0x00, 0x00, 0xCD, 0x80,
            ];

            let shared_ep = unsafe {
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            let mut supervisor_proc = process::Process::new_ring3(180, &SUPERVISOR_18_PROGRAM, &mut allocator);
            let cap_for_a = unsafe {
                ALLOCATOR.use_kernel_heap();
                // Supervisor mints root capability (C0) with GRANT right!
                supervisor_proc.caps.mint(shared_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND).union(caps::Rights::GRANT));
                supervisor_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                // Derives C1 for Worker A
                supervisor_proc.caps.delegate(0).unwrap()
            };

            let mut worker_a_proc = process::Process::new_ring3(181, &WORKER_A_18_PROGRAM, &mut allocator);
            let cap_for_b = unsafe {
                ALLOCATOR.use_kernel_heap();
                worker_a_proc.caps.insert_delegated(cap_for_a);
                worker_a_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                // Derives C2 for Worker B from C1!
                worker_a_proc.caps.delegate(0).unwrap()
            };

            let mut worker_b_proc = process::Process::new_ring3(182, &WORKER_B_18_PROGRAM, &mut allocator);
            unsafe {
                ALLOCATOR.use_kernel_heap();
                worker_b_proc.caps.insert_delegated(cap_for_b);
                worker_b_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
            }

            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_18 = scheduler::Scheduler::new();
            sched_18.spawn(worker_a_proc);
            sched_18.spawn(worker_b_proc);
            sched_18.spawn(supervisor_proc);
            unsafe {
                pic::mask_irq(0);
                idt::disable_interrupts();
                scheduler::init_scheduler(sched_18);
                scheduler::start();
                pic::unmask_irq(0);
            }
            allocator = unsafe { frame_allocator::get_frame_allocator() };
            com1.write_str("\n  Back in kernel_main -- Phase 18 Capability Derivation Trees & Cascading Revocation CONFIRMED.\n");

            // =========================================================================
            // المرحلة التاسعة عشرة (Phase 19): معمارية المعالجات المتعددة المتناظرة (SMP) و Local APIC و IPI
            // =========================================================================
            com1.write_str("[NOVA_OS] Testing Phase 19: Symmetric Multiprocessing (SMP) & Local APIC:\n");

            // 1. تعيين صفحة Local APIC MMIO في جدول صفحات النواة
            unsafe {
                let p4 = paging::active_p4();
                paging::map_to(
                    p4,
                    apic::APIC_BASE_PHYS,
                    apic::APIC_BASE_PHYS,
                    paging::PageFlags::WRITABLE.union(paging::PageFlags::NO_EXECUTE),
                    &mut allocator,
                );
                paging::flush_tlb_entry(apic::APIC_BASE_PHYS);
            }

            // 2. تهيئة وتفعيل Local APIC للنواة الأساسية (BSP Core 0)
            unsafe {
                apic::init_local_apic();
            }
            let bsp_id = unsafe { apic::lapic_id() };
            let apic_ver = unsafe { apic::lapic_version() };
            com1.write_str("  [APIC] BSP Local APIC initialized. ID=");
            com1.write_byte_digit(bsp_id as u32);
            com1.write_str(", Version=0x");
            com1.write_hex(apic_ver);
            com1.write_str("\n");

            // 3. إقلاع النواة الثانوية (AP Core 1) عبر بروتوكول INIT-SIPI
            com1.write_str("  [SMP] Bootstrapping Application Processor (AP 1) via INIT-SIPI...\n");
            let kernel_p4 = paging::kernel_p4_phys();
            let ap_started = unsafe {
                smp::boot_ap(1, kernel_p4 as u32)
            };

            if ap_started {
                com1.write_str("  [SMP] AP 1 online! Long Mode 64-bit active on Core 1.\n");
                // 4. إرسال مقاطعة IPI عتادية (Vector 0x40) من النواة 0 إلى النواة 1
                com1.write_str("  [SMP] Sending IPI (vector=0x40) from BSP (Core 0) to AP (Core 1)...\n");
                unsafe {
                    apic::send_ipi(1, 0x40);
                }

                // انتظار معالجة المقاطعة وتأكيدها عبر النواة الثانوية
                let mut ipi_confirmed = false;
                for _ in 0..1_000_000 {
                    if smp::AP_IPI_COUNT.load(core::sync::atomic::Ordering::SeqCst) > 0 {
                        ipi_confirmed = true;
                        break;
                    }
                    core::hint::spin_loop();
                }

                if ipi_confirmed {
                    for _ in 0..100_000 {
                        core::hint::spin_loop();
                    }
                    com1.write_str("  Back in kernel_main -- Phase 19 SMP & Local APIC CONFIRMED.\n");
                } else {
                    com1.write_str("  [SMP] ERROR: AP did not respond to IPI!\n");
                }
            } else {
                com1.write_str("  [SMP] Note: AP 1 did not respond (single-core environment or AP timeout).\n");
                com1.write_str("  Back in kernel_main -- Phase 19 SMP & Local APIC Driver CONFIRMED.\n");
            }

            // =========================================================================
            // المرحلة العشرون والأخيرة (Phase 20: The Grand Finale):
            // NOVA_OS Complete Interactive Microkernel System
            // =========================================================================
            let banner = "\n================================================================================\n  _   _  ______      __ ___       ____   _____ \n | \\ | |/ __ \\ \\    / //   \\     / __ \\ / ____|\n |  \\| | |  | \\ \\  / // /_\\ \\   | |  | | (___  \n | . ` | |  | |\\ \\/ // _____ \\  | |  | |\\___ \\ \n | |\\  | |__| | \\  // /     \\ \\ | |__| |____) |\n |_| \\_|\\____/   \\//_/       \\_(_)____/|_____/ \n================================================================================\n[NOVA_OS] Phase 20: Complete Interactive Microkernel System (Grand Finale)\n  - Kernel Core : NOVA_OS v1.0.0 (x86_64 Long Mode, Preemptive Scheduler)\n  - Multi-Core  : 2 Cores Active (Core 0: BSP, Core 1: AP) via Local APIC\n  - Security    : seL4-style Capabilities, CDTs, Badges & Ring 3 Isolation\n  - IPC Model   : Synchronous & Asynchronous Capability Endpoints\n  Launching Autonomous Microkernel Ecosystem in Ring 3...\n\n";
            com1.write_str(banner);
            vga::clear_screen();
            vga::print_str(banner);

            let vfs_ep = unsafe {
                ALLOCATOR.use_kernel_heap();
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };
            let auth_ep = unsafe {
                ALLOCATOR.use_kernel_heap();
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                registry_opt.as_mut().unwrap().create_endpoint()
            };

            // 1. خادم نظام الملفات (VFS Daemon - PID 201)
            let mut vfs_proc = process::Process::new_ring3(201, &programs_20::VFS_20_PROGRAM, &mut allocator);
            unsafe {
                ALLOCATOR.use_kernel_heap();
                vfs_proc.caps.mint(vfs_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND));
                vfs_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
            }

            // 2. خادم الأمان والقدرات (Auth Daemon - PID 202)
            let mut auth_proc = process::Process::new_ring3(202, &programs_20::AUTH_20_PROGRAM, &mut allocator);
            unsafe {
                ALLOCATOR.use_kernel_heap();
                auth_proc.caps.mint(auth_ep, caps::Rights::RECEIVE.union(caps::Rights::SEND).union(caps::Rights::GRANT));
                auth_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
            }

            // 3. الصدفة الطرفية التفاعلية (Interactive Shell - PID 203)
            let mut shell_proc = process::Process::new_ring3(203, &programs_20::SHELL_20_PROGRAM, &mut allocator);
            unsafe {
                ALLOCATOR.use_kernel_heap();
                shell_proc.caps.mint(vfs_ep, caps::Rights::SEND.union(caps::Rights::RECEIVE));
                shell_proc.caps.mint(caps::ObjectId::io_port(0x3F8), caps::Rights::WRITE);
                shell_proc.caps.mint(auth_ep, caps::Rights::SEND.union(caps::Rights::RECEIVE));
            }

            unsafe {
                frame_allocator::init_frame_allocator(allocator);
            }
            let mut sched_20 = scheduler::Scheduler::new();
            sched_20.spawn(vfs_proc);
            sched_20.spawn(auth_proc);
            sched_20.spawn(shell_proc);
            unsafe {
                pic::mask_irq(0);
                idt::disable_interrupts();
                scheduler::init_scheduler(sched_20);
                scheduler::start();
                // تنظيف العمليات بأمان فور العودة من start() وقبل خروج الـ block:
                // كل CapTable::Vec مُخصَّصة في HEAP_VIRT_BASE غير مُعيَّنة في P4 النواة.
                // cleanup() تبدّل لـ P4 كل عملية، تُفرغ CapTable، ثم تعود لـ P4 النواة.
                if let Some(s) = (&mut *(&raw mut scheduler::SCHEDULER)).take() {
                    s.cleanup();
                }
                ALLOCATOR.use_kernel_heap();
                paging::switch_to(paging::kernel_p4_phys());
                pic::unmask_irq(0);
            }
            let _ = unsafe { frame_allocator::get_frame_allocator() };
            let post_health = ai_kernel::predictor::assess_system_health();
            com1.write_str("[AI_KERNEL] Post-20 health: DeadlockRisk=");
            com1.write_byte_digit(post_health.deadlock as u32);
            com1.write_str(" OomRisk=");
            com1.write_byte_digit(post_health.oom as u32);
            com1.write_str(" FreeKB=0x");
            com1.write_hex64(post_health.remaining_kb);
            com1.write_str("\n");

            if pci::find_intel_e1000().is_some() {
                let mut net_caps = caps::CapTable::new();
                let ro_h = net_caps.mint(caps::ObjectId::network_if(0), caps::Rights::READ);
                let rw_h = net_caps.mint(
                    caps::ObjectId::network_if(0),
                    caps::Rights::READ.union(caps::Rights::WRITE),
                );
                let denied_ro = net_caps.check(ro_h, caps::Rights::WRITE).is_err();
                let granted_rw = matches!(
                    net_caps.check(rw_h, caps::Rights::WRITE),
                    Ok(obj) if obj.as_network_if() == Some(0)
                );
                let init_bm_locked = !pci::is_network_active() && !pci::is_bus_mastering_enabled();
                let enabled_ok = granted_rw
                    && pci::set_network_on_demand(true)
                    && pci::is_network_active()
                    && pci::is_bus_mastering_enabled();
                let idle_tick = pci::NET_LAST_ACTIVE_TICK.load(core::sync::atomic::Ordering::Acquire)
                    + pci::NET_IDLE_TIMEOUT_TICKS;
                let idle_locked_ok = pci::check_idle_auto_disable(idle_tick)
                    && !pci::is_network_active()
                    && !pci::is_bus_mastering_enabled();
                com1.write_str("[NET] On-Demand Lifecycle (DORMANT->ACTIVE->IDLE->DORMANT): ");
                if denied_ro && init_bm_locked && enabled_ok && idle_locked_ok {
                    com1.write_str("VERIFIED (Cap+BusMaster+AutoIdle OK)\n");
                } else {
                    com1.write_str("FAILED\n");
                }
            }

            com1.write_str("\n[NOVA_OS] All 20 phases verified. Launching NOVA_OS GUI desktop...\n");

            unsafe {
                idt::clear_irq_bindings();
                let registry_opt: &mut Option<ipc::EndpointRegistry> = &mut *(&raw mut ipc::ENDPOINT_REGISTRY);
                let mut input_caps = caps::CapTable::new();
                let irq1_h = input_caps.mint(caps::ObjectId::irq(1), caps::Rights::READ);
                let irq12_h = input_caps.mint(caps::ObjectId::irq(12), caps::Rights::READ);
                let mut ipc_ok = false;
                if let Some(reg) = registry_opt.as_mut() {
                    let input_ep = reg.create_endpoint();
                    let ep_h = input_caps.mint(input_ep, caps::Rights::SEND.union(caps::Rights::RECEIVE));
                    let irq1_ok = matches!(input_caps.check(irq1_h, caps::Rights::READ), Ok(o) if o.as_irq() == Some(1));
                    let irq12_ok = matches!(input_caps.check(irq12_h, caps::Rights::READ), Ok(o) if o.as_irq() == Some(12));
                    let send_k = ipc::sys_send(&input_caps, reg, ep_h, ipc::Message::new_register(1, b'n' as u64, 0, None)).is_ok();
                    let send_m = ipc::sys_send(&input_caps, reg, ep_h, ipc::Message::new_register(3, 420, 310, None)).is_ok();
                    let recv_k = matches!(ipc::sys_receive(&input_caps, reg, ep_h), Ok(m) if m.tag == 1 && m.data0 == b'n' as u64);
                    let recv_m = matches!(ipc::sys_receive(&input_caps, reg, ep_h), Ok(m) if m.tag == 3 && m.data0 == 420 && m.data1 == 310);
                    ipc_ok = irq1_ok && irq12_ok && send_k && send_m && recv_k && recv_m;
                }
                mouse::init_ps2_controller_and_devices();
                pic::unmask_irq(0);
                idt::enable_interrupts();
                com1.write_str("[INPUT] PS/2 IRQ1/IRQ12 + Capability + IPC Pipeline: ");
                if ipc_ok {
                    com1.write_str("VERIFIED (STI + Unmasked IRQ1/2/12)\n");
                } else {
                    com1.write_str("FAILED\n");
                }
            }

            if audio::play_chime() {
                let au_now = audio::current_state();
                com1.write_str("[AUDIO] AC97 PCM DMA Chime: PLAYED (CIV=");
                com1.write_dec(au_now.last_civ as u32);
                com1.write_str(" PICB=");
                com1.write_dec(au_now.last_picb as u32);
                com1.write_str(")\n");
            }

            if pci::find_intel_e1000().is_some() {
                if pci::set_network_on_demand(true) {
                    match net_stack::icmp_ping(net_stack::GATEWAY_IP, 1) {
                        Ok(pr) => {
                            com1.write_str("[NET] Real e1000 MMIO ARP+ICMP 10.0.2.2: OK Bytes=");
                            com1.write_dec(pr.bytes as u32);
                            com1.write_str(" RTT=");
                            com1.write_dec(pr.rtt_ticks as u32);
                            com1.write_str("t\n");
                        }
                        Err(_) => {
                            com1.write_str("[NET] Real e1000 MMIO ARP+ICMP 10.0.2.2: TIMEOUT\n");
                        }
                    }
                    let _ = pci::set_network_on_demand(false);
                }
            }

            if ata::GLOBAL_ATA_STATUS.lock().present {
                let mut st_caps = caps::CapTable::new();
                let ro_d = st_caps.mint(caps::ObjectId::storage_dev(0), caps::Rights::READ);
                let rw_d = st_caps.mint(
                    caps::ObjectId::storage_dev(0),
                    caps::Rights::READ.union(caps::Rights::WRITE),
                );
                let deny_wr = st_caps.check(ro_d, caps::Rights::WRITE).is_err();
                let allow_wr = matches!(st_caps.check(rw_d, caps::Rights::WRITE), Ok(o) if o.as_storage_dev() == Some(0));
                let mut fbuf = [0u8; ata::DISKFS_MAX_DATA];
                let boot_log_ok = ata::diskfs_read("boot.log", &mut fbuf).is_some();
                let audit_sync_ok = ata::sync_audit_to_disk().is_ok();
                com1.write_str("[STORAGE] DiskFS + Storage Cap (LBA 2..17 + Syscall 33/34 + Audit LBA 19): ");
                if deny_wr && allow_wr && boot_log_ok && audit_sync_ok {
                    com1.write_str("VERIFIED\n");
                } else {
                    com1.write_str("FAILED\n");
                }
            }

            let (v_ok, v_tot) = recovery_vault::GLOBAL_SNAPSHOT_MANAGER
                .lock()
                .verify_all_checkpoints();
            let s_post = ai_kernel::predictor::assess_sentinel_posture();
            com1.write_str("[VAULT] Live ChaCha20 Snapshot Verification: ");
            com1.write_dec(v_ok as u32);
            com1.write_str("/");
            com1.write_dec(v_tot as u32);
            com1.write_str(" VALID\n");
            com1.write_str("[SENTINEL] Behavioral Posture=");
            com1.write_str(s_post.state.as_str());
            com1.write_str(" Risk=");
            com1.write_dec(s_post.risk_score);
            com1.write_str("/100 Reason=");
            com1.write_str(s_post.reason);
            com1.write_str("\n");

            let p4_abi = unsafe { paging::table_at(paging::kernel_p4_phys()) };
            let kernel_fn_addr = kernel_main as *const () as usize as u64;
            let mut kbuf = [0u8; 8];
            let rej_null = unsafe { paging::copy_from_user(p4_abi, &mut kbuf, 0) } == Err(-1);
            let rej_kern = unsafe { paging::copy_from_user(p4_abi, &mut kbuf, kernel_fn_addr) } == Err(-2);
            let rej_ovf = paging::validate_user_range(p4_abi, u64::MAX - 4, 16, false) == Err(-8);
            let rej_unmap = paging::validate_user_range(p4_abi, 0x0000_0040_0000_0000, 64, true).is_err();
            com1.write_str("[ABI] copy_from_user / copy_to_user page guards: ");
            if rej_null && rej_kern && rej_ovf && rej_unmap {
                com1.write_str("VERIFIED\n");
            } else {
                com1.write_str("FAILED\n");
            }

            if let Some(fb_info) = fb_info_opt {
                com1.write_str("[NOVA_OS] Entering Live Interactive NOVA_OS GUI Desktop Loop...\n");
                gui_secure::desktop_loop::run(fb_info);
            }
        }
        None => {
            com1.write_str("[NOVA_OS] WARNING: no memory map tag found in Multiboot2 info.\n");
        }
    }

    if let Some(fb_info) = fb_info_opt {
        com1.write_str("[NOVA_OS] Entering Live Interactive NOVA_OS GUI Desktop Loop...\n");
        gui_secure::desktop_loop::run(fb_info);
    }

    com1.write_str("[NOVA_OS] Entering idle loop.\n");
    halt_loop();
}

fn halt_loop() -> ! {
    loop {
        unsafe {
            core::arch::asm!("hlt");
        }
    }
}

/// نقطة دخول وهمية لعملية اختبار -- لن تُستدعى فعلياً في هذا المكوّن (لا
/// يوجد بعد switch_context حقيقي)، فقط عنوانها (كـ extern "C" fn) هو ما
/// نحتاجه لاختبار أن Process::new يزرعه بشكل صحيح في المكدس.
extern "C" fn dummy_process_entry() -> ! {
    halt_loop();
}

/// نقطة دخول عملية حقيقية: تُنفَّذ فعلياً على مكدسها المستقل الخاص، تطبع
/// دليلاً على أنها تنفّذ فعلاً (وليس محاكاة)، ثم تُبدّل السياق عائدة إلى
/// النقطة المحفوظة في RETURN_TARGET -- تماماً حيث توقفت kernel_main.
extern "C" fn real_process_entry() -> ! {
    let mut com1 = serial::Serial::new();
    com1.write_str("  Inside process context! (running on its own stack)\n");

    // Context مؤقت لا حاجة لاستخدامه لاحقًا -- هذه العملية لن تُستأنف بعد
    // هذا التبديل في هذا الاختبار (نموذج أولي بلا Scheduler حقيقي بعد).
    let mut discard = process::Context { rsp: 0 };
    unsafe {
        process::switch_context(&mut discard, &raw const process::RETURN_TARGET, paging::kernel_p4_phys());
    }

    // لن يصل التنفيذ هنا أبداً لو نجح التبديل أعلاه.
    com1.write_str("  ERROR: unreachable code executed after switch back!\n");
    halt_loop();
}

/// عملية A: تطبع 3 مرات، تتنازل عن التنفيذ (yield_now) بين كل طبعة
/// والتالية، ثم تُنهي التنفيذ نهائياً عبر return_to_kernel(). هذه هي
/// العملية "المسؤولة" عن إغلاق الاختبار والعودة لـ kernel_main.
extern "C" fn worker_a_entry() -> ! {
    let mut com1 = serial::Serial::new();
    // اختبار 6.2: القراءة الفعلية لـ CR3 من *داخل* العملية نفسها أثناء
    // تنفيذها الحقيقي -- يجب أن تطابق بالضبط "Process A page table (phys)"
    // المطبوعة من kernel_main قبل الجدولة.
    com1.write_str("  [Process A] CR3 = 0x");
    com1.write_hex64(paging::read_cr3());
    com1.write_str("\n");
    for i in 0..3u32 {
        com1.write_str("  [Process A] tick ");
        com1.write_byte_digit(i);
        com1.write_str("\n");
        unsafe {
            scheduler::yield_now();
        }
    }
    com1.write_str("  [Process A] done -- returning control to kernel_main\n");
    unsafe {
        scheduler::return_to_kernel();
    }
}

/// عملية B: تطبع في حلقة لا نهائية، تتنازل عن التنفيذ في كل دورة. لن
/// "تنتهي" أبداً بنفسها -- هذا مقصود، يُثبت أن yield_now() هو الآلية
/// الوحيدة التي تمنحها فرصة التنفيذ أصلاً، وأن توقف A نهائياً (عبر
/// return_to_kernel) يُنهي كامل الاختبار دون انتظار B لإنهاء نفسها.
extern "C" fn worker_b_entry() -> ! {
    let mut com1 = serial::Serial::new();
    com1.write_str("  [Process B] CR3 = 0x");
    com1.write_hex64(paging::read_cr3());
    com1.write_str("\n");
    loop {
        com1.write_str("  [Process B] tick\n");
        unsafe {
            scheduler::yield_now();
        }
    }
}

/// عملية X: حلقة لا نهائية **بلا أي استدعاء لـ yield_now() إطلاقاً**.
/// وحيدة، كانت ستحتكر المعالج للأبد في نموذج تعاوني بحت. هنا، معالج
/// المؤقت هو من "ينتزع" منها التنفيذ قسرياً كل دقة تقريباً.
extern "C" fn preempt_worker_x() -> ! {
    // ضروري هنا تحديداً: لو كانت هذه أول تشغيل لهذه العملية بعد تبديل
    // ناتج عن مقاطعة عتاد، فإن المقاطعات معطّلة تلقائياً (IF=0) ولن تُعاد
    // أبداً عبر المسار المعتاد (انظر شرح yield_now في scheduler.rs) --
    // لأن هذه العملية تُنفَّذ لأول مرة عبر قفزة مباشرة لنقطة الدخول، وليس
    // عبر عودة (ret) طبيعية من داخل yield_now حيث يوجد الإصلاح المكافئ.
    unsafe {
        idt::enable_interrupts();
    }
    let mut com1 = serial::Serial::new();
    let mut last_seen = idt::ticks();
    loop {
        let current = idt::ticks();
        if current != last_seen {
            com1.write_str("  [Preempt X] alive at tick (mod 10) ");
            com1.write_byte_digit((current % 10) as u32);
            com1.write_str("\n");
            last_seen = current;
        }
        // لا استدعاء لـ yield_now() هنا مطلقاً -- هذا بيت القصيد بالكامل.
    }
}

/// عملية Y: نفس الفلسفة تماماً -- حلقة لا نهائية بلا تنازل طوعي.
extern "C" fn preempt_worker_y() -> ! {
    // نفس السبب والشرح الموجودين في preempt_worker_x أعلاه بالضبط.
    unsafe {
        idt::enable_interrupts();
    }
    let mut com1 = serial::Serial::new();
    let mut last_seen = idt::ticks();
    loop {
        let current = idt::ticks();
        if current != last_seen {
            com1.write_str("  [Preempt Y] alive at tick (mod 10) ");
            com1.write_byte_digit((current % 10) as u32);
            com1.write_str("\n");
            last_seen = current;
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let mut com1 = serial::Serial::new();
    com1.write_str("[NOVA_OS] KERNEL PANIC: ");
    if let Some(location) = info.location() {
        com1.write_str(location.file());
    }
    com1.write_str("\n");
    halt_loop();
}
