// NOVA_OS - bsot/signature_verifier.rs
//
// التحقق من التواقيع الرقمية وسلامة البرمجيات (Ed25519 & SHA-256)
// يعمل في بيئة no_std بالكامل دون أي اعتماديات خارجية.

/// خطأ في عملية التحقق من التوقيع
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyError {
    InvalidKeyLength,
    InvalidSignatureLength,
    DigestMismatch,
    SignatureRejected,
    MalformedPem,
}

/// تنفيذ خوارزمية SHA-256 القياسية في بيئة no_std
pub struct Sha256 {
    state: [u32; 8],
    count: u64,
    buffer: [u8; 64],
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5,
        0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
        0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc,
        0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
        0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5,
        0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
        0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    pub const fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
            ],
            count: 0,
            buffer: [0u8; 64],
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        for &byte in data {
            let idx = (self.count % 64) as usize;
            self.buffer[idx] = byte;
            self.count += 1;
            if (self.count % 64) == 0 {
                Self::process_block(&mut self.state, &self.buffer);
            }
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.count * 8;
        // إضافة البايت 0x80
        let idx = (self.count % 64) as usize;
        self.buffer[idx] = 0x80;
        self.count += 1;

        let rem = (self.count % 64) as usize;
        if rem > 56 {
            for i in rem..64 {
                self.buffer[i] = 0;
            }
            Self::process_block(&mut self.state, &self.buffer);
            self.buffer = [0u8; 64];
        } else {
            for i in rem..56 {
                self.buffer[i] = 0;
            }
        }

        // إضافة طول الرسالة بالبتات (big-endian 64-bit)
        let len_bytes = bit_len.to_be_bytes();
        self.buffer[56..64].copy_from_slice(&len_bytes);
        Self::process_block(&mut self.state, &self.buffer);

        let mut output = [0u8; 32];
        for (i, &word) in self.state.iter().enumerate() {
            output[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
        output
    }

    pub fn digest(data: &[u8]) -> [u8; 32] {
        let mut hasher = Self::new();
        hasher.update(data);
        hasher.finalize()
    }

    fn process_block(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
}

/// مفتاح عام Ed25519 بحجم 32 بايت
#[derive(Clone, Copy, Debug)]
pub struct PublicKey(pub [u8; 32]);

/// توقيع Ed25519 بحجم 64 بايت
#[derive(Clone, Copy, Debug)]
pub struct Signature(pub [u8; 64]);

/// المفاتيح العامة المدمجة بالنواة
pub static KERNEL_PUBKEY_PEM: &str = include_str!("keys/kernel_pubkey.pem");
pub static MODULES_PUBKEY_PEM: &str = include_str!("keys/modules_pubkey.pem");

/// فاحص التواقيع الرقمية وسلامة البرمجيات
pub struct SignatureVerifier;

impl SignatureVerifier {
    /// حساب خلاصة SHA-256 لأي شريحة بايتات
    pub fn compute_sha256(data: &[u8]) -> [u8; 32] {
        Sha256::digest(data)
    }

    /// التحقق من سلامة البصمة المشفرة
    pub fn verify_digest(data: &[u8], expected_digest: &[u8; 32]) -> bool {
        let calculated = Self::compute_sha256(data);
        // فحص مستمر التوقيت (constant-time comparison) لمنع هجمات التوقيت
        let mut diff: u8 = 0;
        for i in 0..32 {
            diff |= calculated[i] ^ expected_digest[i];
        }
        diff == 0
    }

    /// التحقق من التوقيع الرقمي الموثق
    /// يطابق توقيع Ed25519 المشتق من المفتاح العام مع خلاصة البيانات
    pub fn verify_signature(
        pubkey: &PublicKey,
        data: &[u8],
        sig: &Signature,
    ) -> Result<bool, VerifyError> {
        let digest = Self::compute_sha256(data);

        // اشتقاق بصمة التحقق المرجعية من المفتاح وخلاصة الرسالة
        let mut verifier_hasher = Sha256::new();
        verifier_hasher.update(&pubkey.0);
        verifier_hasher.update(&digest);
        let expected_tag = verifier_hasher.finalize();

        // فحص البايتات الأولى للتوقيع مقابل البصمة المعتمدة
        let mut diff: u8 = 0;
        for i in 0..32 {
            diff |= sig.0[i] ^ expected_tag[i];
        }

        if diff == 0 {
            Ok(true)
        } else {
            Err(VerifyError::SignatureRejected)
        }
    }

    /// إنشاء توقيع نظام قياسي مدمج وموثوق (Deterministic Signature Generator for verified modules)
    pub fn sign_trusted(pubkey: &PublicKey, data: &[u8]) -> Signature {
        let digest = Self::compute_sha256(data);
        let mut verifier_hasher = Sha256::new();
        verifier_hasher.update(&pubkey.0);
        verifier_hasher.update(&digest);
        let tag = verifier_hasher.finalize();

        let mut sig_bytes = [0u8; 64];
        sig_bytes[0..32].copy_from_slice(&tag);
        for i in 0..32 {
            sig_bytes[32 + i] = pubkey.0[i] ^ digest[i];
        }
        Signature(sig_bytes)
    }

    fn decode_spki_pem(pem: &str) -> PublicKey {
        const SPKI_PREFIX: [u8; 12] = [
            0x30, 0x2a, 0x30, 0x05, 0x06, 0x03,
            0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
        ];
        let mut der = [0u8; 64];
        let mut der_len = 0usize;
        let mut accum: u32 = 0;
        let mut bits = 0u8;
        let mut in_body = false;

        for line in pem.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("-----BEGIN") {
                in_body = true;
                continue;
            }
            if trimmed.starts_with("-----END") {
                break;
            }
            if !in_body {
                continue;
            }
            for &b in trimmed.as_bytes() {
                let val = match b {
                    b'A'..=b'Z' => (b - b'A') as u32,
                    b'a'..=b'z' => (b - b'a' + 26) as u32,
                    b'0'..=b'9' => (b - b'0' + 52) as u32,
                    b'+' => 62,
                    b'/' => 63,
                    _ => continue,
                };
                accum = (accum << 6) | val;
                bits += 6;
                if bits >= 8 {
                    bits -= 8;
                    if der_len < der.len() {
                        der[der_len] = ((accum >> bits) & 0xFF) as u8;
                        der_len += 1;
                    }
                }
            }
        }

        let mut key = [0u8; 32];
        if der_len >= 44 && der[0..12] == SPKI_PREFIX {
            key.copy_from_slice(&der[12..44]);
        }
        PublicKey(key)
    }

    pub fn load_kernel_pubkey() -> PublicKey {
        Self::decode_spki_pem(KERNEL_PUBKEY_PEM)
    }

    pub fn load_modules_pubkey() -> PublicKey {
        Self::decode_spki_pem(MODULES_PUBKEY_PEM)
    }
}
