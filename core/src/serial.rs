// NOVA_OS - core/src/serial.rs
//
// سائق دنيا لمنفذ COM1 (UART 16550) عبر منافذ I/O مباشرة.
// هذا هو "قناة السجل الموثوقة" الأولى في النظام؛ لاحقًا سيصبح هذا الدور
// من مسؤولية bsot/secure_log/audit.rs بشكل رسمي مع ضمان Write-Only كامل.

const COM1_PORT: u16 = 0x3f8;

pub struct Serial;

impl Serial {
    pub fn new() -> Self {
        unsafe {
            // تعطيل المقاطعات، ضبط سرعة 38400 باود، 8N1 -- إعداد قياسي دنيا
            outb(COM1_PORT + 1, 0x00);
            outb(COM1_PORT + 3, 0x80);
            outb(COM1_PORT + 0, 0x03);
            outb(COM1_PORT + 1, 0x00);
            outb(COM1_PORT + 3, 0x03);
            outb(COM1_PORT + 2, 0xC7);
            outb(COM1_PORT + 4, 0x0B);
        }
        Serial
    }

    pub fn write_str(&mut self, s: &str) {
        for byte in s.bytes() {
            self.write_byte(byte);
        }
    }

    pub fn write_hex(&mut self, mut value: u32) {
        const HEX_CHARS: &[u8; 16] = b"0123456789abcdef";
        let mut buf = [0u8; 8];
        for i in (0..8).rev() {
            buf[i] = HEX_CHARS[(value & 0xf) as usize];
            value >>= 4;
        }
        for b in buf.iter() {
            self.write_byte(*b);
        }
    }

    fn write_byte(&mut self, byte: u8) {
        unsafe {
            while (inb(COM1_PORT + 5) & 0x20) == 0 {}
            outb(COM1_PORT, byte);
        }
    }
}

unsafe fn outb(port: u16, value: u8) {
    core::arch::asm!("out dx, al", in("dx") port, in("al") value);
}

unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    core::arch::asm!("in al, dx", out("al") value, in("dx") port);
    value
}
