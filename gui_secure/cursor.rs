// NOVA_OS - gui_secure/cursor.rs
//
// مشغل مؤشر الفأرة العتادي فائق الدقة (Hardware-Style Arrow Pointer Cursor)

use super::framebuffer::{Color, Framebuffer};

pub const CURSOR_WIDTH:  usize = 16;
pub const CURSOR_HEIGHT: usize = 16;

/// مخطط نقطي لمؤشر الفأرة الكلاسيكي (16x16 بكسل)
/// 'W': إطار أبيض محدد
/// 'C': جسم المؤشر بلون سماوي ناصع
/// '.': بكسل شفاف لا يطمس خلفية سطح المكتب
const CURSOR_PATTERN: [&str; 16] = [
    "W...............",
    "WW..............",
    "WCW.............",
    "WCCW............",
    "WCCCW...........",
    "WCCCCW..........",
    "WCCCCCW.........",
    "WCCCCCCW........",
    "WCCCCCCCW.......",
    "WCCCCCCCCW......",
    "WCCCCWWWWWW.....",
    "WCCWWC..........",
    "WCW..WCC........",
    "WW....WCC.......",
    "W......WW.......",
    "................",
];

pub struct Cursor;

impl Cursor {
    /// رسم مؤشر الفأرة عند الإحداثيات (x, y) مع اقتطاع آمن عند حدود الشاشة
    pub fn render(fb: &mut Framebuffer, x: usize, y: usize) {
        let sw = fb.screen_width();
        let sh = fb.screen_height();
        for (dy, row) in CURSOR_PATTERN.iter().enumerate() {
            let py = y + dy;
            if py >= sh {
                break;
            }
            for (dx, ch) in row.chars().enumerate() {
                let px = x + dx;
                if px >= sw {
                    break;
                }
                match ch {
                    'W' => fb.set_pixel(px, py, Color::WHITE),
                    'C' => fb.set_pixel(px, py, Color::CYAN),
                    _   => {}
                }
            }
        }
    }
}
