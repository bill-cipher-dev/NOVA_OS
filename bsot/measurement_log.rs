// NOVA_OS - bsot/measurement_log.rs
//
// سجل القياسات التراكمي المشفر (IMA-style Measurement Log)
// ومحاكاة سجلات عتاد TPM 2.0 PCR (Platform Configuration Registers).

use super::signature_verifier::Sha256;
use crate::spinlock::Spinlock;

/// عدد سجلات PCR القياسية (0 إلى 7)
pub const NUM_PCR: usize = 8;
pub const PCR_BOOTLOADER: usize = 0;
pub const PCR_HARDWARE:   usize = 1;
pub const PCR_KERNEL:     usize = 2;
pub const PCR_POLICY:     usize = 3;
pub const PCR_CMDLINE:    usize = 4;
pub const PCR_MODULES:    usize = 5;
pub const PCR_STATE:      usize = 6;
pub const PCR_CERTS:      usize = 7;

/// حدث قياس مشفر في سجل IMA
#[derive(Clone, Copy, Debug)]
pub struct MeasurementEvent {
    pub pcr_index: usize,
    pub event_name: &'static str,
    pub digest: [u8; 32],
}

/// سجل قياسات النظام مع سجلات TPM PCR
pub struct MeasurementLog {
    pcrs: [[u8; 32]; NUM_PCR],
    events: [Option<MeasurementEvent>; 32],
    event_count: usize,
}

impl MeasurementLog {
    pub const fn new() -> Self {
        Self {
            pcrs: [[0u8; 32]; NUM_PCR],
            events: [const { None }; 32],
            event_count: 0,
        }
    }

    /// تمديد سجل PCR بخلاصة قياس جديدة (TPM Extend Operation):
    /// PCR[i] = SHA256(PCR[i] || Hash(Data))
    pub fn extend_pcr(&mut self, pcr_index: usize, data_hash: &[u8; 32]) {
        if pcr_index >= NUM_PCR { return; }

        let mut hasher = Sha256::new();
        hasher.update(&self.pcrs[pcr_index]);
        hasher.update(data_hash);
        self.pcrs[pcr_index] = hasher.finalize();
    }

    /// تسجيل حدث قياس أمني كامل مع تمديد سجل PCR المناسب
    pub fn measure(&mut self, pcr_index: usize, event_name: &'static str, data: &[u8]) {
        let digest = Sha256::digest(data);
        self.extend_pcr(pcr_index, &digest);

        if self.event_count < self.events.len() {
            self.events[self.event_count] = Some(MeasurementEvent {
                pcr_index,
                event_name,
                digest,
            });
            self.event_count += 1;
        }
    }

    /// قراءة القيمة الحالية لسجل PCR معين
    pub fn get_pcr(&self, pcr_index: usize) -> [u8; 32] {
        if pcr_index < NUM_PCR {
            self.pcrs[pcr_index]
        } else {
            [0u8; 32]
        }
    }

    /// عدد الأحداث المسجلة حتى الآن
    pub fn count(&self) -> usize {
        self.event_count
    }

    /// استرجاع حدث معين من السجل
    pub fn get_event(&self, index: usize) -> Option<MeasurementEvent> {
        if index < self.event_count {
            self.events[index]
        } else {
            None
        }
    }
}

/// السجل العام المحمي بقفل دوران Spinlock
pub static GLOBAL_MEASUREMENT_LOG: Spinlock<MeasurementLog> = Spinlock::new(MeasurementLog::new());

/// واجهة سهلة لتسجيل قياس حدث مباشرة
pub fn log_measurement(pcr: usize, event: &'static str, data: &[u8]) {
    GLOBAL_MEASUREMENT_LOG.lock().measure(pcr, event, data);
}

/// قراءة سجل PCR
pub fn read_pcr(pcr: usize) -> [u8; 32] {
    GLOBAL_MEASUREMENT_LOG.lock().get_pcr(pcr)
}
