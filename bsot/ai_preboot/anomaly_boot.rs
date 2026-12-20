static TINYML_MODEL_BYTES: &[u8] = include_bytes!("tinyml_model.tflite");

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct BootTelemetry {
    pub hash_ok: u8,
    pub tamper_ok: u8,
    pub sig_status: i32,
    pub paging_ok: u8,
    pub module_count: u32,
    pub sec_version: u32,
    pub min_sec_version: u32,
    pub kernel_bytes: u64,
    pub canary_ok: u8,
}

#[derive(Debug, Clone, Copy)]
struct TinyMlModel {
    weights: [i8; 8],
    bias: i32,
    scale_num: u32,
    scale_den: u32,
}

fn read_u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn read_i32_le(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn parse_tflite_model(blob: &[u8]) -> Option<TinyMlModel> {
    if blob.len() < 36 {
        return None;
    }
    if &blob[4..8] != b"TFL3" {
        return None;
    }
    let version = read_u32_le(blob, 8);
    let num_features = read_u32_le(blob, 12);
    if version != 3 || num_features != 8 {
        return None;
    }

    let mut weights = [0i8; 8];
    for i in 0..8 {
        weights[i] = blob[16 + i] as i8;
    }
    let bias = read_i32_le(blob, 24);
    let scale_num = read_u32_le(blob, 28);
    let scale_den = read_u32_le(blob, 32);
    if scale_den == 0 {
        return None;
    }

    Some(TinyMlModel {
        weights,
        bias,
        scale_num,
        scale_den,
    })
}

pub fn extract_features(t: &BootTelemetry) -> [i8; 8] {
    [
        if t.hash_ok != 0 { 0 } else { 10 },
        if t.tamper_ok != 0 { 0 } else { 12 },
        if t.sig_status == 0 {
            0
        } else if t.sig_status == 1 {
            1
        } else {
            12
        },
        if t.paging_ok != 0 { 0 } else { 10 },
        if t.module_count > 0 && t.module_count <= 16 { 0 } else { 6 },
        if t.sec_version >= t.min_sec_version { 0 } else { 15 },
        if t.kernel_bytes <= (16 * 1024 * 1024) { 0 } else { 8 },
        if t.canary_ok != 0 { 0 } else { 10 },
    ]
}

pub fn infer_boot_anomaly(t: &BootTelemetry) -> Option<u32> {
    let model = parse_tflite_model(TINYML_MODEL_BYTES)?;
    let features = extract_features(t);

    let mut acc: i32 = model.bias;
    for i in 0..8 {
        acc = acc.saturating_add((features[i] as i32) * (model.weights[i] as i32));
    }

    if acc <= 0 {
        return Some(0);
    }

    let scaled = ((acc as u64).saturating_mul(model.scale_num as u64)) / (model.scale_den as u64);
    Some(if scaled > 100 { 100 } else { scaled as u32 })
}
