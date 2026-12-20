use super::font::FontRenderer;
use super::framebuffer::{Color, Framebuffer, Rect};
use super::hud_theme::{draw_hud_brackets, theme_palette, NovaHudTheme, COLOR_AMBER, COLOR_CYAN, COLOR_EMERALD};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SurfaceId(pub u32);

#[derive(Clone, Copy, Debug)]
pub struct Surface {
    pub id: SurfaceId,
    pub owner_pid: u64,
    pub bounds: Rect,
    pub title: &'static str,
    pub visible: bool,
    pub z_order: u32,
    pub bg_color: Color,
}

impl Surface {
    pub const fn new(
        id: u32,
        owner_pid: u64,
        bounds: Rect,
        title: &'static str,
    ) -> Self {
        Self {
            id: SurfaceId(id),
            owner_pid,
            bounds,
            title,
            visible: true,
            z_order: 0,
            bg_color: Color::rgb(13, 20, 38),
        }
    }

    pub fn set_pixel_clipped(&self, fb: &mut Framebuffer, rel_x: usize, rel_y: usize, color: Color) {
        if rel_x < self.bounds.width && rel_y < self.bounds.height {
            fb.set_pixel(self.bounds.x + rel_x, self.bounds.y + rel_y, color);
        }
    }

    pub fn fill_rect_clipped(&self, fb: &mut Framebuffer, rel_rect: Rect, color: Color) {
        let x_start = core::cmp::min(rel_rect.x, self.bounds.width);
        let y_start = core::cmp::min(rel_rect.y, self.bounds.height);
        let x_end = core::cmp::min(rel_rect.x + rel_rect.width, self.bounds.width);
        let y_end = core::cmp::min(rel_rect.y + rel_rect.height, self.bounds.height);

        let abs_rect = Rect::new(
            self.bounds.x + x_start,
            self.bounds.y + y_start,
            x_end.saturating_sub(x_start),
            y_end.saturating_sub(y_start),
        );
        fb.fill_rect(abs_rect, color);
    }

    pub fn draw_text_clipped(
        &self,
        fb: &mut Framebuffer,
        rel_x: usize,
        rel_y: usize,
        text: &str,
        fg: Color,
        bg: Option<Color>,
    ) {
        if rel_y + 8 > self.bounds.height {
            return;
        }
        let mut cur_x = rel_x;
        for ch in text.chars() {
            if cur_x + 8 > self.bounds.width {
                break;
            }
            FontRenderer::draw_char(fb, self.bounds.x + cur_x, self.bounds.y + rel_y, ch, fg, bg);
            cur_x += 8;
        }
    }

    pub fn is_close_button(&self, x: usize, y: usize) -> bool {
        let cls_x = self.bounds.x + self.bounds.width.saturating_sub(22);
        x >= cls_x && x < cls_x + 16 && y >= self.bounds.y + 5 && y < self.bounds.y + 19
    }

    pub fn is_minimize_button(&self, x: usize, y: usize) -> bool {
        let min_x = self.bounds.x + self.bounds.width.saturating_sub(42);
        x >= min_x && x < min_x + 16 && y >= self.bounds.y + 5 && y < self.bounds.y + 19
    }

    pub fn is_resize_grip(&self, x: usize, y: usize) -> bool {
        let gx = self.bounds.x + self.bounds.width.saturating_sub(14);
        let gy = self.bounds.y + self.bounds.height.saturating_sub(14);
        x >= gx && x < self.bounds.x + self.bounds.width && y >= gy && y < self.bounds.y + self.bounds.height
    }

    pub fn is_titlebar(&self, x: usize, y: usize) -> bool {
        x >= self.bounds.x && x < self.bounds.x + self.bounds.width &&
        y >= self.bounds.y && y < self.bounds.y + 24
    }

    pub fn accent_color(&self, net_active: bool) -> Color {
        match self.owner_pid {
            100 => COLOR_CYAN,
            201 => Color::rgb(56, 189, 248),
            205 => Color::rgb(249, 115, 22),
            300 => COLOR_EMERALD,
            204 => if net_active { COLOR_CYAN } else { COLOR_AMBER },
            _ => COLOR_CYAN,
        }
    }

    pub fn render_frame(&self, fb: &mut Framebuffer, is_focused: bool, net_active: bool) {
        self.render_frame_themed(fb, is_focused, net_active, 0);
    }

    pub fn render_frame_themed(&self, fb: &mut Framebuffer, is_focused: bool, net_active: bool, ui_theme: u8) {
        if !self.visible {
            return;
        }

        let pal = theme_palette(ui_theme);
        let accent = if self.owner_pid == 203 || self.owner_pid == 100 {
            pal.accent
        } else {
            self.accent_color(net_active)
        };
        fb.fill_rect(self.bounds, pal.win_bg);

        let title_bar = Rect::new(self.bounds.x, self.bounds.y, self.bounds.width, 24);
        let title_color = if is_focused { pal.win_title_focus } else { pal.win_title_idle };
        fb.fill_rect(title_bar, title_color);
        if is_focused {
            fb.fill_rect(Rect::new(self.bounds.x, self.bounds.y, self.bounds.width, 2), accent);
        }

        NovaHudTheme::render_window_controls(fb, self.bounds.x, self.bounds.y, self.bounds.width, accent);

        let line_y = self.bounds.y + 24;
        for x in self.bounds.x..self.bounds.x + self.bounds.width {
            fb.set_pixel(x, line_y, pal.bar_border);
        }

        let border_color = if is_focused { accent } else { pal.bar_border };
        fb.draw_rect(self.bounds, border_color);

        if is_focused && self.bounds.x >= 2 && self.bounds.y >= 2 {
            draw_hud_brackets(
                fb,
                Rect::new(self.bounds.x - 2, self.bounds.y - 2, self.bounds.width + 4, self.bounds.height + 4),
                10,
                accent,
            );
        }

        /* Bottom-right corner resize grip */
        let gx = self.bounds.x + self.bounds.width.saturating_sub(10);
        let gy = self.bounds.y + self.bounds.height.saturating_sub(10);
        fb.fill_rect(Rect::new(gx, gy, 8, 8), accent);

        let title_x = self.bounds.x + 26;
        let title_y = self.bounds.y + 8;
        let max_chars = self.bounds.width.saturating_sub(74) / 8;
        let text_color = if is_focused { Color::WHITE } else { Color::LIGHT_GRAY };
        let mut cx = title_x;
        for (idx, ch) in self.title.chars().enumerate() {
            if idx >= max_chars {
                break;
            }
            FontRenderer::draw_char(fb, cx, title_y, ch, text_color, None);
            cx += 8;
        }
    }
}
