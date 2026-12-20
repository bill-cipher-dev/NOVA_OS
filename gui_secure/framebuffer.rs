// NOVA_OS - gui_secure/framebuffer.rs
// Linear Framebuffer, Double-Buffering, Dirty-Rect Fast Path & Bochs VBE DISPI Scaling

use crate::spinlock::Spinlock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const BLACK:      Color = Color(0xFF_00_00_00);
    pub const WHITE:      Color = Color(0xFF_FF_FF_FF);
    pub const RED:        Color = Color(0xFF_E7_4C_3C);
    pub const GREEN:      Color = Color(0xFF_2E_CC_71);
    pub const BLUE:       Color = Color(0xFF_34_98_DB);
    pub const CYAN:       Color = Color(0xFF_1A_BC_9C);
    pub const YELLOW:     Color = Color(0xFF_F1_C4_0F);
    pub const DARK_GRAY:  Color = Color(0xFF_2C_3E_50);
    pub const MID_GRAY:   Color = Color(0xFF_34_49_5E);
    pub const LIGHT_GRAY: Color = Color(0xFF_BD_C3_C7);
    pub const NAVY:       Color = Color(0xFF_0F_17_2A);

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Color(0xFF_00_00_00 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x:      usize,
    pub y:      usize,
    pub width:  usize,
    pub height: usize,
}

impl Rect {
    pub const fn new(x: usize, y: usize, width: usize, height: usize) -> Self {
        Self { x, y, width, height }
    }

    pub fn contains(&self, px: usize, py: usize) -> bool {
        px >= self.x && px < self.x + self.width &&
        py >= self.y && py < self.y + self.height
    }

    pub fn clamp_x(&self, px: usize) -> usize {
        if px < self.x { self.x }
        else if px >= self.x + self.width { self.x + self.width - 1 }
        else { px }
    }

    pub fn clamp_y(&self, py: usize) -> usize {
        if py < self.y { self.y }
        else if py >= self.y + self.height { self.y + self.height - 1 }
        else { py }
    }
}

pub const SCREEN_WIDTH:  usize = 800;
pub const SCREEN_HEIGHT: usize = 600;
pub const MAX_FB_WIDTH:  usize = 1280;
pub const MAX_FB_HEIGHT: usize = 768;

const VBE_DISPI_IOPORT_INDEX: u16 = 0x01CE;
const VBE_DISPI_IOPORT_DATA:  u16 = 0x01CF;

#[inline]
unsafe fn outw(port: u16, val: u16) {
    core::arch::asm!("out dx, ax", in("dx") port, in("ax") val, options(nomem, nostack));
}

#[inline]
unsafe fn inw(port: u16) -> u16 {
    let val: u16;
    core::arch::asm!("in ax, dx", in("dx") port, out("ax") val, options(nomem, nostack));
    val
}

pub unsafe fn vbe_set_resolution(width: u16, height: u16, bpp: u16) -> bool {
    let w = (width as usize).clamp(640, MAX_FB_WIDTH) as u16;
    let h = (height as usize).clamp(480, MAX_FB_HEIGHT) as u16;
    outw(VBE_DISPI_IOPORT_INDEX, 0);
    let id = inw(VBE_DISPI_IOPORT_DATA);
    if !(0xB0C0..=0xB0C6).contains(&id) {
        return false;
    }
    outw(VBE_DISPI_IOPORT_INDEX, 4);
    outw(VBE_DISPI_IOPORT_DATA, 0);
    outw(VBE_DISPI_IOPORT_INDEX, 1);
    outw(VBE_DISPI_IOPORT_DATA, w);
    outw(VBE_DISPI_IOPORT_INDEX, 2);
    outw(VBE_DISPI_IOPORT_DATA, h);
    outw(VBE_DISPI_IOPORT_INDEX, 3);
    outw(VBE_DISPI_IOPORT_DATA, bpp);
    outw(VBE_DISPI_IOPORT_INDEX, 6);
    outw(VBE_DISPI_IOPORT_DATA, w);
    outw(VBE_DISPI_IOPORT_INDEX, 7);
    outw(VBE_DISPI_IOPORT_DATA, h);
    outw(VBE_DISPI_IOPORT_INDEX, 8);
    outw(VBE_DISPI_IOPORT_DATA, 0);
    outw(VBE_DISPI_IOPORT_INDEX, 9);
    outw(VBE_DISPI_IOPORT_DATA, 0);
    outw(VBE_DISPI_IOPORT_INDEX, 4);
    outw(VBE_DISPI_IOPORT_DATA, 0x41);
    true
}

pub struct Framebuffer {
    backbuffer:   [u32; MAX_FB_WIDTH * MAX_FB_HEIGHT],
    scene_buffer: [u32; MAX_FB_WIDTH * MAX_FB_HEIGHT],
    width:        usize,
    height:       usize,
    dirty_rect:   Option<Rect>,
}

impl Framebuffer {
    pub const fn new() -> Self {
        Self {
            backbuffer:   [0xFF_0F_17_2A; MAX_FB_WIDTH * MAX_FB_HEIGHT],
            scene_buffer: [0xFF_0F_17_2A; MAX_FB_WIDTH * MAX_FB_HEIGHT],
            width:        SCREEN_WIDTH,
            height:       SCREEN_HEIGHT,
            dirty_rect:   None,
        }
    }

    pub fn screen_width(&self) -> usize {
        self.width
    }

    pub fn screen_height(&self) -> usize {
        self.height
    }

    pub fn resize(&mut self, new_w: usize, new_h: usize) -> (usize, usize) {
        self.width = new_w.clamp(640, MAX_FB_WIDTH);
        self.height = new_h.clamp(480, MAX_FB_HEIGHT);
        self.dirty_rect = Some(Rect::new(0, 0, self.width, self.height));
        (self.width, self.height)
    }

    pub fn active_len(&self) -> usize {
        self.width.saturating_mul(self.height)
    }

    pub fn commit_scene(&mut self) {
        let len = self.active_len();
        self.scene_buffer[..len].copy_from_slice(&self.backbuffer[..len]);
    }

    pub fn commit_scene_rect(&mut self, rect: Rect) {
        let x0 = core::cmp::min(rect.x, self.width);
        let y0 = core::cmp::min(rect.y, self.height);
        let x1 = core::cmp::min(rect.x.saturating_add(rect.width), self.width);
        let y1 = core::cmp::min(rect.y.saturating_add(rect.height), self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let span = x1 - x0;
        for y in y0..y1 {
            let off = y * self.width + x0;
            self.scene_buffer[off..off + span].copy_from_slice(&self.backbuffer[off..off + span]);
        }
    }

    pub fn restore_rect_from_scene(&mut self, rect: Rect) {
        let x0 = core::cmp::min(rect.x, self.width);
        let y0 = core::cmp::min(rect.y, self.height);
        let x1 = core::cmp::min(rect.x.saturating_add(rect.width), self.width);
        let y1 = core::cmp::min(rect.y.saturating_add(rect.height), self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let span = x1 - x0;
        for y in y0..y1 {
            let off = y * self.width + x0;
            self.backbuffer[off..off + span].copy_from_slice(&self.scene_buffer[off..off + span]);
        }
    }

    pub fn fill_row(&mut self, y: usize, color: Color) {
        if y < self.height {
            let start = y * self.width;
            self.backbuffer[start..start + self.width].fill(color.0);
        }
    }

    pub fn draw_hline(&mut self, x0: usize, x1: usize, y: usize, color: Color) {
        if y < self.height {
            let s = x0.min(self.width);
            let e = x1.min(self.width);
            if e > s {
                let row = y * self.width;
                self.backbuffer[row + s..row + e].fill(color.0);
            }
        }
    }

    pub fn draw_vline(&mut self, x: usize, y0: usize, y1: usize, color: Color) {
        if x < self.width {
            let s = y0.min(self.height);
            let e = y1.min(self.height);
            for y in s..e {
                self.backbuffer[y * self.width + x] = color.0;
            }
        }
    }

    pub fn clear(&mut self, color: Color) {
        let len = self.active_len();
        for pixel in self.backbuffer[..len].iter_mut() {
            *pixel = color.0;
        }
        self.dirty_rect = Some(Rect::new(0, 0, self.width, self.height));
    }

    pub fn set_pixel(&mut self, x: usize, y: usize, color: Color) {
        let idx = y.saturating_mul(self.width).saturating_add(x);
        if x < self.width && y < self.height && idx < self.backbuffer.len() {
            self.backbuffer[idx] = color.0;
        }
    }

    pub fn get_pixel(&self, x: usize, y: usize) -> Color {
        if x < self.width && y < self.height {
            Color(self.backbuffer[y * self.width + x])
        } else {
            Color::BLACK
        }
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        let x_end = core::cmp::min(rect.x.saturating_add(rect.width), self.width);
        let y_end = core::cmp::min(rect.y.saturating_add(rect.height), self.height);
        if rect.x >= x_end || rect.y >= y_end {
            return;
        }

        for y in rect.y..y_end {
            let row_offset = y * self.width;
            for x in rect.x..x_end {
                self.backbuffer[row_offset + x] = color.0;
            }
        }
    }

    pub fn draw_rect(&mut self, rect: Rect, border_color: Color) {
        let x_end = core::cmp::min(rect.x.saturating_add(rect.width), self.width);
        let y_end = core::cmp::min(rect.y.saturating_add(rect.height), self.height);
        if rect.x >= x_end || rect.y >= y_end {
            return;
        }

        for x in rect.x..x_end {
            self.set_pixel(x, rect.y, border_color);
            self.set_pixel(x, y_end - 1, border_color);
        }
        for y in rect.y..y_end {
            self.set_pixel(rect.x, y, border_color);
            self.set_pixel(x_end - 1, y, border_color);
        }
    }

    pub fn buffer_ptr(&self) -> *const u32 {
        self.backbuffer.as_ptr()
    }

    pub unsafe fn present(&self, lfb_addr: u64, pitch: u32, fb_width: u32, fb_height: u32) {
        let src_w = self.width;
        let src_h = self.height;
        let dst_w = fb_width as usize;
        let dst_h = fb_height as usize;
        let pitch_u32s = (pitch as usize) / 4;
        let dst_ptr = lfb_addr as *mut u32;

        if dst_w == src_w && dst_h == src_h {
            for y in 0..src_h {
                let src_row = self.backbuffer[y * src_w..(y + 1) * src_w].as_ptr();
                unsafe {
                    core::ptr::copy_nonoverlapping(src_row, dst_ptr.add(y * pitch_u32s), src_w);
                }
            }
            return;
        }

        for dy in 0..dst_h {
            let sy = (dy * src_h) / dst_h.max(1);
            let sy = if sy >= src_h { src_h - 1 } else { sy };
            let src_row = &self.backbuffer[sy * src_w..(sy + 1) * src_w];

            for dx in 0..dst_w {
                let sx = (dx * src_w) / dst_w.max(1);
                let sx = if sx >= src_w { src_w - 1 } else { sx };
                unsafe {
                    core::ptr::write_volatile(dst_ptr.add(dy * pitch_u32s + dx), src_row[sx]);
                }
            }
        }
    }

    pub unsafe fn present_rect(
        &self,
        lfb_addr: u64,
        pitch: u32,
        fb_width: u32,
        fb_height: u32,
        rect: Rect,
    ) {
        let dst_w = fb_width as usize;
        let dst_h = fb_height as usize;
        if dst_w != self.width || dst_h != self.height {
            self.present(lfb_addr, pitch, fb_width, fb_height);
            return;
        }

        let x0 = core::cmp::min(rect.x, self.width);
        let y0 = core::cmp::min(rect.y, self.height);
        let x1 = core::cmp::min(rect.x.saturating_add(rect.width), self.width);
        let y1 = core::cmp::min(rect.y.saturating_add(rect.height), self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }

        let span = x1 - x0;
        let pitch_u32s = (pitch as usize) / 4;
        let dst_ptr = lfb_addr as *mut u32;

        for y in y0..y1 {
            let src_ptr = self.backbuffer[y * self.width + x0..].as_ptr();
            unsafe {
                core::ptr::copy_nonoverlapping(src_ptr, dst_ptr.add(y * pitch_u32s + x0), span);
            }
        }
    }
}

pub static GLOBAL_FRAMEBUFFER: Spinlock<Framebuffer> = Spinlock::new(Framebuffer::new());
