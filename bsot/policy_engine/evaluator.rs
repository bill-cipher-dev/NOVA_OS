static BSOT_POLICY_YAML: &str = include_str!("bsot_policy.yaml");

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootDecision {
    Allow = 0,
    Restricted = 1,
    Recovery = 2,
    Halt = 3,
}

#[derive(Debug, Clone, Copy)]
pub struct BsotPolicy {
    pub allow_max_risk: u32,
    pub restricted_max_risk: u32,
    pub recovery_max_risk: u32,
    pub halt_on_tamper: bool,
    pub halt_on_hash_fail: bool,
    pub halt_on_bad_sig: bool,
    pub allow_unsigned_dev: bool,
    pub min_security_version: u32,
}

fn parse_u32(s: &str) -> Option<u32> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut val: u32 = 0;
    for b in trimmed.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.saturating_mul(10).saturating_add((b - b'0') as u32);
    }
    Some(val)
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

pub fn load_policy() -> BsotPolicy {
    let mut policy = BsotPolicy {
        allow_max_risk: 30,
        restricted_max_risk: 60,
        recovery_max_risk: 85,
        halt_on_tamper: true,
        halt_on_hash_fail: true,
        halt_on_bad_sig: true,
        allow_unsigned_dev: true,
        min_security_version: 1,
    };

    for line in BSOT_POLICY_YAML.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, raw_val)) = line.split_once(':') {
            let key = key.trim();
            let val = raw_val.trim();
            match key {
                "allow_max_risk" => if let Some(v) = parse_u32(val) { policy.allow_max_risk = v; },
                "restricted_max_risk" => if let Some(v) = parse_u32(val) { policy.restricted_max_risk = v; },
                "recovery_max_risk" => if let Some(v) = parse_u32(val) { policy.recovery_max_risk = v; },
                "halt_on_tamper" => if let Some(v) = parse_bool(val) { policy.halt_on_tamper = v; },
                "halt_on_hash_fail" => if let Some(v) = parse_bool(val) { policy.halt_on_hash_fail = v; },
                "halt_on_bad_sig" => if let Some(v) = parse_bool(val) { policy.halt_on_bad_sig = v; },
                "allow_unsigned_dev" => if let Some(v) = parse_bool(val) { policy.allow_unsigned_dev = v; },
                "min_security_version" => if let Some(v) = parse_u32(val) { policy.min_security_version = v; },
                _ => {}
            }
        }
    }

    policy
}

pub fn evaluate_boot(
    hash_ok: bool,
    sig_status: i32, // 0=verified, 1=unsigned_dev, <0=invalid
    tamper_ok: bool,
    sec_version: u32,
    risk_score: u32,
) -> BootDecision {
    let p = load_policy();

    if sec_version < p.min_security_version {
        return BootDecision::Halt;
    }
    if !hash_ok && p.halt_on_hash_fail {
        return BootDecision::Halt;
    }
    if !tamper_ok && p.halt_on_tamper {
        return BootDecision::Halt;
    }
    if sig_status < 0 && p.halt_on_bad_sig {
        return BootDecision::Halt;
    }
    if sig_status == 1 && !p.allow_unsigned_dev {
        return BootDecision::Halt;
    }

    if risk_score <= p.allow_max_risk {
        BootDecision::Allow
    } else if risk_score <= p.restricted_max_risk {
        BootDecision::Restricted
    } else if risk_score <= p.recovery_max_risk {
        BootDecision::Recovery
    } else {
        BootDecision::Halt
    }
}

#[no_mangle]
pub extern "C" fn bsot_policy_evaluate(
    hash_ok: i32,
    sig_status: i32,
    tamper_ok: i32,
    sec_version: u32,
    risk_score: u32,
) -> i32 {
    evaluate_boot(
        hash_ok != 0,
        sig_status,
        tamper_ok != 0,
        sec_version,
        risk_score,
    ) as i32
}
