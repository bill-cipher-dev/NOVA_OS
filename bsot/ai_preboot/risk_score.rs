use super::anomaly_boot::{BootTelemetry, infer_boot_anomaly};

pub fn compute_boot_risk(t: &BootTelemetry) -> u32 {
    let ml_score = match infer_boot_anomaly(t) {
        Some(s) => s,
        None => 100, // corrupted tinyml_model.tflite triggers critical risk
    };

    let mut penalty: u32 = 0;
    if t.hash_ok == 0 {
        penalty = penalty.saturating_add(50);
    }
    if t.tamper_ok == 0 {
        penalty = penalty.saturating_add(60);
    }
    if t.sig_status < 0 {
        penalty = penalty.saturating_add(60);
    } else if t.sig_status == 1 {
        penalty = penalty.saturating_add(10);
    }
    if t.paging_ok == 0 {
        penalty = penalty.saturating_add(50);
    }
    if t.sec_version < t.min_sec_version {
        penalty = penalty.saturating_add(70);
    }

    let total = ml_score.saturating_add(penalty);
    if total > 100 { 100 } else { total }
}

#[no_mangle]
pub extern "C" fn bsot_ai_preboot_score(t: *const BootTelemetry) -> u32 {
    if t.is_null() {
        return 100;
    }
    let telemetry = unsafe { &*t };
    compute_boot_risk(telemetry)
}
