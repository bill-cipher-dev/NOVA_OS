#![allow(dead_code)]

pub mod framebuffer;
pub mod font;
pub mod surface;
pub mod compositor;
pub mod cursor;
pub mod hud_theme;
pub mod desktop_loop;

pub use framebuffer::{Color, Rect, GLOBAL_FRAMEBUFFER};
pub use compositor::GLOBAL_COMPOSITOR;
