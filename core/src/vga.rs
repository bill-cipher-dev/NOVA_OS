// NOVA_OS - core/src/vga.rs
//
// كاتب نصي دنيا فوق ذاكرة VGA النصية (0xB8000). هذا مؤقت لأغراض التشخيص
// في Phase 1 فقط؛ سيُستبدل في gui_secure/core/renderer_vulkan.cpp لاحقًا
// بواجهة رسومية كاملة تعمل فوق وضع رسومي حقيقي (framebuffer) بدل النص.

const VGA_BUFFER: *mut u8 = 0xb8000 as *mut u8;
const VGA_WIDTH: usize = 80;
const VGA_HEIGHT: usize = 25;
const LIGHT_GREEN_ON_BLACK: u8 = 0x0a;

pub struct Writer {
    col: usize,
    row: usize,
}

impl Writer {
    pub fn new() -> Self {
        Writer { col: 0, row: 0 }
    }

    pub fn clear_screen(&mut self) {
        for i in 0..(VGA_WIDTH * VGA_HEIGHT) {
            unsafe {
                *VGA_BUFFER.add(i * 2) = b' ';
                *VGA_BUFFER.add(i * 2 + 1) = LIGHT_GREEN_ON_BLACK;
            }
        }
        self.col = 0;
        self.row = 0;
    }

    pub fn write_str(&mut self, s: &str) {
        for byte in s.bytes() {
            self.write_byte(byte);
        }
    }

    fn write_byte(&mut self, byte: u8) {
        if byte == b'\n' {
            self.new_line();
            return;
        }

        if self.col >= VGA_WIDTH {
            self.new_line();
        }

        let offset = (self.row * VGA_WIDTH + self.col) * 2;
        unsafe {
            *VGA_BUFFER.add(offset) = byte;
            *VGA_BUFFER.add(offset + 1) = LIGHT_GREEN_ON_BLACK;
        }
        self.col += 1;
    }

    fn new_line(&mut self) {
        self.col = 0;
        self.row += 1;
        if self.row >= VGA_HEIGHT {
            self.row = 0; // مؤقت: لا يوجد scroll بعد
        }
    }
}
