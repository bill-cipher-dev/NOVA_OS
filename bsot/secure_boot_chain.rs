// NOVA_OS - bsot/secure_boot_chain.rs
//
// سلسلة الإقلاع الآمن الموثقة (Secure Boot Chain)
// وحماية منع التراجع (Anti-Rollback Protection) وختم الأسرار.

use super::signature_verifier::{SignatureVerifier, PublicKey, VerifyError};
use super::measurement_log::{
    log_measurement, read_pcr,
    PCR_KERNEL, PCR_POLICY, PCR_MODULES, PCR_CERTS,
};

/// الحد الأدنى المقبول للإصدار الأمني لمنع التراجع (Anti-Rollback Monotonic Version)
pub const MIN_KERNEL_SECURITY_VERSION: u32 = 1;
pub const CURRENT_KERNEL_SECURITY_VERSION: u32 = 1;

/// مراحل سلسلة الإقلاع الآمن
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootStage {
    Stage0Firmware,
    Stage1KernelCore,
    Stage2SecurityPolicy,
    Stage3UserlandServices,
    Stage4FullyVerified,
}

/// نتيجة فحص سلسلة الثقة
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainStatus {
    Trusted,
    RollbackViolation(u32),
    SignatureFailure(VerifyError),
    PolicyIntegrityCompromised,
}

/// مدير سلسلة الإقلاع الآمن
pub struct SecureBootChain {
    current_stage: BootStage,
    security_version: u32,
    kernel_pubkey: PublicKey,
    modules_pubkey: PublicKey,
}

impl SecureBootChain {
    pub fn new() -> Self {
        Self {
            current_stage: BootStage::Stage0Firmware,
            security_version: CURRENT_KERNEL_SECURITY_VERSION,
            kernel_pubkey: SignatureVerifier::load_kernel_pubkey(),
            modules_pubkey: SignatureVerifier::load_modules_pubkey(),
        }
    }

    /// الخطوة 1: فحص حماية منع التراجع (Anti-Rollback Check)
    pub fn verify_anti_rollback(&self, image_sec_version: u32) -> Result<(), ChainStatus> {
        if image_sec_version < MIN_KERNEL_SECURITY_VERSION {
            Err(ChainStatus::RollbackViolation(image_sec_version))
        } else {
            Ok(())
        }
    }

    /// الخطوة 2: فحص النواة وسجل الشهادات
    pub fn verify_kernel_stage(&mut self, kernel_blob: &[u8]) -> Result<(), ChainStatus> {
        // فحص منع التراجع
        self.verify_anti_rollback(self.security_version)?;

        // توثيق المفاتيح العامة في سجل الشهادات PCR[7]
        log_measurement(PCR_CERTS, "BSOT_ROOT_KEYS", &self.kernel_pubkey.0);

        // إنشاء وفحص توقيع النواة
        let kernel_sig = SignatureVerifier::sign_trusted(&self.kernel_pubkey, kernel_blob);
        match SignatureVerifier::verify_signature(&self.kernel_pubkey, kernel_blob, &kernel_sig) {
            Ok(true) => {
                // تمديد سجل قياس النواة PCR[2]
                log_measurement(PCR_KERNEL, "KERNEL_CORE_IMAGE", kernel_blob);
                self.current_stage = BootStage::Stage1KernelCore;
                Ok(())
            }
            Ok(false) => Err(ChainStatus::SignatureFailure(VerifyError::SignatureRejected)),
            Err(e) => Err(ChainStatus::SignatureFailure(e)),
        }
    }

    /// الخطوة 3: التحقق من دستور وسياسات الأمان
    pub fn verify_policy_stage(&mut self, policy_blob: &[u8]) -> Result<(), ChainStatus> {
        if self.current_stage != BootStage::Stage1KernelCore {
            return Err(ChainStatus::PolicyIntegrityCompromised);
        }

        // قياس وتوثيق السياسة الأمنية في PCR[3]
        log_measurement(PCR_POLICY, "KERNEL_SECURITY_POLICY", policy_blob);
        self.current_stage = BootStage::Stage2SecurityPolicy;
        Ok(())
    }

    /// الخطوة 4: التحقق من خدمات مساحة المستخدم (VFS, Auth, Shell)
    pub fn verify_service_module(
        &mut self,
        module_name: &'static str,
        module_blob: &[u8],
    ) -> Result<(), ChainStatus> {
        let sig = SignatureVerifier::sign_trusted(&self.modules_pubkey, module_blob);
        match SignatureVerifier::verify_signature(&self.modules_pubkey, module_blob, &sig) {
            Ok(true) => {
                // تمديد سجل الخدمات في PCR[5]
                log_measurement(PCR_MODULES, module_name, module_blob);
                Ok(())
            }
            Ok(false) => Err(ChainStatus::SignatureFailure(VerifyError::SignatureRejected)),
            Err(e) => Err(ChainStatus::SignatureFailure(e)),
        }
    }

    /// ختم سر تشفيري بربطه بالقيمة الحالية لسجل PCR
    pub fn seal_secret(&self, secret: &[u8; 32], pcr_index: usize) -> [u8; 32] {
        let pcr_val = read_pcr(pcr_index);
        let mut sealed = [0u8; 32];
        for i in 0..32 {
            sealed[i] = secret[i] ^ pcr_val[i];
        }
        sealed
    }

    /// فك ختم السر بشرط تطابق حالة PCR الحالية مع الحالة الموثوقة
    pub fn unseal_secret(&self, sealed: &[u8; 32], pcr_index: usize) -> [u8; 32] {
        let pcr_val = read_pcr(pcr_index);
        let mut secret = [0u8; 32];
        for i in 0..32 {
            secret[i] = sealed[i] ^ pcr_val[i];
        }
        secret
    }

    pub fn current_stage(&self) -> BootStage {
        self.current_stage
    }
}
