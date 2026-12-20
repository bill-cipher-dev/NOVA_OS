use super::framebuffer::{Color, Framebuffer, Rect};
use super::font::FontRenderer;

pub const COLOR_HUD_BAR: Color = Color(0xFF_09_0F_1E);
pub const COLOR_HUD_BORDER: Color = Color(0xFF_21_33_56);
pub const COLOR_DOCK_BG: Color = Color(0xFF_0B_13_26);
pub const COLOR_DOCK_BORDER: Color = Color(0xFF_26_46_73);
pub const COLOR_CYAN: Color = Color(0xFF_38_BD_F8);
pub const COLOR_EMERALD: Color = Color(0xFF_2E_CC_71);
pub const COLOR_AMBER: Color = Color(0xFF_F5_9E_0B);
pub const COLOR_CORAL: Color = Color(0xFF_EF_44_44);

pub const MENU_BAR_HEIGHT: usize = 26;
pub const DOCK_WIDTH: usize = 476;
pub const DOCK_HEIGHT: usize = 54;

pub const WALLPAPER_NAMES: [&str; 4] = [
    "MIDNIGHT NOVA",
    "DEEP OCEAN",
    "CYBER MATRIX",
    "AURORA NEBULA",
];

#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub name: &'static str,
    pub code: &'static str,
    pub bar_bg: Color,
    pub bar_border: Color,
    pub dock_bg: Color,
    pub dock_border: Color,
    pub accent: Color,
    pub win_bg: Color,
    pub win_title_focus: Color,
    pub win_title_idle: Color,
}

pub const UI_THEMES: [ThemePalette; 3] = [
    ThemePalette {
        name: "NOVA DARK",
        code: "THM:NVA",
        bar_bg: Color(0xFF_09_0F_1E),
        bar_border: Color(0xFF_21_33_56),
        dock_bg: Color(0xFF_0B_13_26),
        dock_border: Color(0xFF_26_46_73),
        accent: Color(0xFF_38_BD_F8),
        win_bg: Color(0xFF_0D_14_26),
        win_title_focus: Color(0xFF_14_1F_3A),
        win_title_idle: Color(0xFF_0F_16_29),
    },
    ThemePalette {
        name: "UBUNTU NOCT",
        code: "THM:UBU",
        bar_bg: Color(0xFF_18_0D_22),
        bar_border: Color(0xFF_48_24_52),
        dock_bg: Color(0xFF_1E_11_2B),
        dock_border: Color(0xFF_6E_2E_44),
        accent: Color(0xFF_E9_54_20),
        win_bg: Color(0xFF_14_0D_20),
        win_title_focus: Color(0xFF_29_17_38),
        win_title_idle: Color(0xFF_1B_11_28),
    },
    ThemePalette {
        name: "ARCTIC SLATE",
        code: "THM:ARC",
        bar_bg: Color(0xFF_0B_16_28),
        bar_border: Color(0xFF_2D_4B_73),
        dock_bg: Color(0xFF_0F_1D_32),
        dock_border: Color(0xFF_3B_6A_9C),
        accent: Color(0xFF_60_A5_FA),
        win_bg: Color(0xFF_0E_1A_2D),
        win_title_focus: Color(0xFF_18_2D_4D),
        win_title_idle: Color(0xFF_11_20_38),
    },
];

pub fn theme_palette(ui_theme: u8) -> ThemePalette {
    UI_THEMES[(ui_theme as usize) % UI_THEMES.len()]
}

pub const LAUNCHER_APPS: [(&str, u64, &str); 6] = [
    ("NOVA SHELL", 203, "Ring 3 Console"),
    ("FIREFOX LITE", 205, "HTTP/Sim Viewer"),
    ("VFS EXPLORER", 201, "Files & Disk"),
    ("SENTINEL MON", 300, "Caps & AI Health"),
    ("NET POLICY", 204, "On-Demand e1000"),
    ("ADV SETTINGS", 100, "Net/Sec/Sys/UI"),
];

pub fn dock_rect(sw: usize, sh: usize) -> Rect {
    let x = sw.saturating_sub(DOCK_WIDTH) / 2;
    let y = sh.saturating_sub(DOCK_HEIGHT + 10);
    Rect::new(x, y, DOCK_WIDTH, DOCK_HEIGHT)
}

pub fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    for start in 0..=(hb.len() - nb.len()) {
        let mut matched = true;
        for i in 0..nb.len() {
            if hb[start + i].to_ascii_lowercase() != nb[i].to_ascii_lowercase() {
                matched = false;
                break;
            }
        }
        if matched {
            return true;
        }
    }
    false
}

pub struct NovaHudTheme;

impl NovaHudTheme {
    pub fn render_wallpaper(fb: &mut Framebuffer, wallpaper_id: u8) {
        let sw = fb.screen_width();
        let sh = fb.screen_height();
        let wid = wallpaper_id % 4;
        let step = match wid {
            1 => 56usize,
            2 => 32usize,
            3 => 64usize,
            _ => 48usize,
        };

        for y in 0..sh {
            let (r, g, b, ar, ag, ab) = match wid {
                1 => (
                    6 + (10 * y) / sh,
                    16 + (26 * y) / sh,
                    36 + (46 * y) / sh,
                    8u8, 22u8, 34u8,
                ),
                2 => (
                    4 + (10 * y) / sh,
                    18 + (24 * y) / sh,
                    16 + (18 * y) / sh,
                    8u8, 22u8, 16u8,
                ),
                3 => (
                    12 + (24 * y) / sh,
                    14 + (14 * y) / sh,
                    38 + (36 * y) / sh,
                    14u8, 22u8, 32u8,
                ),
                _ => (
                    7 + (11 * y) / sh,
                    11 + (17 * y) / sh,
                    26 + (34 * y) / sh,
                    8u8, 14u8, 26u8,
                ),
            };
            let base = Color::rgb(r as u8, g as u8, b as u8);
            if (y >= MENU_BAR_HEIGHT) && ((y - MENU_BAR_HEIGHT) % step == 0) {
                let grid_col = Color::rgb(
                    (r as u8).saturating_add(ar),
                    (g as u8).saturating_add(ag),
                    (b as u8).saturating_add(ab),
                );
                fb.fill_row(y, grid_col);
            } else {
                fb.fill_row(y, base);
            }
        }

        let v_col = match wid {
            1 => Color::rgb(18, 42, 74),
            2 => Color::rgb(16, 48, 36),
            3 => Color::rgb(30, 44, 76),
            _ => Color::rgb(17, 30, 56),
        };
        let mut gx = 0usize;
        while gx < sw {
            fb.draw_vline(gx, MENU_BAR_HEIGHT, sh, v_col);
            gx += step;
        }

        if wid == 0 || wid == 3 {
            let star_col = if wid == 3 {
                Color::rgb(145, 225, 255)
            } else {
                Color::rgb(96, 165, 250)
            };
            let mut sy = MENU_BAR_HEIGHT + 20;
            while sy < sh {
                let mut sx = ((sy * 19) % 61) + 14;
                while sx < sw {
                    fb.set_pixel(sx, sy, star_col);
                    if (sy + sx) % 3 == 0 {
                        fb.set_pixel(sx + 1, sy, Color::rgb(56, 189, 248));
                    }
                    sx += 97;
                }
                sy += 44;
            }
        }

        let bracket_col = match wid {
            1 => Color::rgb(38, 118, 175),
            2 => Color::rgb(32, 110, 78),
            3 => Color::rgb(78, 110, 185),
            _ => Color::rgb(42, 82, 148),
        };
        draw_hud_brackets(
            fb,
            Rect::new(4, MENU_BAR_HEIGHT + 3, sw - 8, sh - MENU_BAR_HEIGHT - 6),
            12,
            bracket_col,
        );
    }

    pub fn render_menu_bar(
        fb: &mut Framebuffer,
        active_app: &str,
        net_active: bool,
        auto_tiling: bool,
        launcher_open: bool,
        wallpaper_id: u8,
        ui_theme: u8,
    ) {
        let sw = fb.screen_width();
        let pal = theme_palette(ui_theme);
        fb.fill_rect(Rect::new(0, 0, sw, MENU_BAR_HEIGHT), pal.bar_bg);
        fb.fill_rect(Rect::new(0, 0, sw, 2), pal.accent);
        for x in 0..sw {
            fb.set_pixel(x, MENU_BAR_HEIGHT - 1, pal.bar_border);
        }

        /* Unified Launcher pill */
        let l_bg = if launcher_open { Color::rgb(18, 56, 78) } else { pal.win_title_focus };
        let l_fg = if launcher_open { pal.accent } else { Color::WHITE };
        let l_rect = Rect::new(4, 4, 56, 18);
        fb.fill_rect(l_rect, l_bg);
        fb.draw_rect(l_rect, pal.accent);
        draw_diamond_filled(fb, 13, 13, 4, pal.accent);
        FontRenderer::draw_text(fb, 21, 9, "NOVA", l_fg, None);

        let display_app = match active_app {
            "NET POLICY // 204" => "NET",
            "ADVANCED SETTINGS // 100" => "SETTNG",
            "NOVA SHELL // 203" => "SHELL",
            "FIREFOX LITE // 205" => "FIREFOX",
            "VFS EXPLORER // 201" => "VFS",
            "SENTINEL & CAPS // 300" => "SENTNL",
            other => other,
        };
        FontRenderer::draw_text(fb, 64, 9, display_app, Color::LIGHT_GRAY, None);

        /* Hybrid Snap, Auto-Tiling, Wallpaper, and Theme Controls */
        let snap_btns = [(126, "L"), (146, "R"), (166, "M")];
        for &(bx, lbl) in &snap_btns {
            let r = Rect::new(bx, 4, 18, 18);
            fb.fill_rect(r, pal.win_title_focus);
            fb.draw_rect(r, pal.bar_border);
            FontRenderer::draw_text(fb, bx + 5, 9, lbl, pal.accent, None);
        }

        let (t_bg, t_fg, t_txt) = if auto_tiling {
            (Color::rgb(16, 56, 44), COLOR_EMERALD, "TILE:ON")
        } else {
            (pal.win_title_idle, Color::LIGHT_GRAY, "TILE:OF")
        };
        let t_rect = Rect::new(188, 4, 60, 18);
        fb.fill_rect(t_rect, t_bg);
        fb.draw_rect(t_rect, t_fg);
        FontRenderer::draw_text(fb, 191, 9, t_txt, t_fg, None);

        let bg_rect = Rect::new(252, 4, 56, 18);
        fb.fill_rect(bg_rect, pal.win_title_focus);
        fb.draw_rect(bg_rect, pal.bar_border);
        let bg_lbl = match wallpaper_id % 4 {
            1 => "BG:OCN",
            2 => "BG:MAT",
            3 => "BG:AUR",
            _ => "BG:NGT",
        };
        FontRenderer::draw_text(fb, 256, 9, bg_lbl, pal.accent, None);

        let thm_rect = Rect::new(312, 4, 58, 18);
        fb.fill_rect(thm_rect, pal.win_title_focus);
        fb.draw_rect(thm_rect, pal.accent);
        FontRenderer::draw_text(fb, 314, 9, pal.code, Color::WHITE, None);

        /* Right Security & Hardware Zone anchored cleanly from sw */
        let post = crate::ai_kernel::predictor::assess_sentinel_posture();
        let (sec_bg, sec_fg, sec_txt) = match post.state {
            crate::ai_kernel::predictor::SentinelState::Alert => {
                (Color::rgb(64, 18, 22), COLOR_CORAL, "SEC:ALT")
            }
            crate::ai_kernel::predictor::SentinelState::Watch => {
                (Color::rgb(52, 36, 16), COLOR_AMBER, "SEC:WCH")
            }
            crate::ai_kernel::predictor::SentinelState::Normal => {
                (Color::rgb(14, 34, 32), COLOR_EMERALD, "SEC:OK")
            }
        };
        let sec_x = sw.saturating_sub(424);
        let sec_rect = Rect::new(sec_x, 4, 60, 18);
        fb.fill_rect(sec_rect, sec_bg);
        fb.draw_rect(sec_rect, sec_fg);
        FontRenderer::draw_text(fb, sec_x + 4, 9, sec_txt, sec_fg, None);

        let net_x = sw.saturating_sub(360);
        let (net_bg, net_fg, net_txt) = if net_active {
            (Color::rgb(12, 56, 70), pal.accent, "NET:ACTIVE")
        } else {
            (Color::rgb(28, 32, 46), COLOR_AMBER, "NET:DORMANT")
        };
        let pill = Rect::new(net_x, 4, 96, 18);
        fb.fill_rect(pill, net_bg);
        fb.draw_rect(pill, net_fg);
        FontRenderer::draw_text(fb, net_x + 4, 9, net_txt, net_fg, None);

        let w_st = crate::wireless::status();
        let wf_x = sw.saturating_sub(260);
        let (wf_bg, wf_fg, wf_txt) = if !w_st.wifi_hw {
            (Color::rgb(24, 26, 38), Color::LIGHT_GRAY, "WF:NOHW")
        } else if w_st.wifi_active {
            (Color::rgb(12, 56, 70), pal.accent, "WF:ACT ")
        } else {
            (Color::rgb(28, 32, 46), COLOR_AMBER, "WF:LOCK")
        };
        fb.fill_rect(Rect::new(wf_x, 4, 62, 18), wf_bg);
        fb.draw_rect(Rect::new(wf_x, 4, 62, 18), wf_fg);
        FontRenderer::draw_text(fb, wf_x + 3, 9, wf_txt, wf_fg, None);

        let bt_x = sw.saturating_sub(194);
        let (bt_bg, bt_fg, bt_txt) = if !w_st.bt_hw {
            (Color::rgb(24, 26, 38), Color::LIGHT_GRAY, "BT:NOHW")
        } else if w_st.bt_active {
            (Color::rgb(12, 56, 70), pal.accent, "BT:ACT ")
        } else {
            (Color::rgb(28, 32, 46), COLOR_AMBER, "BT:LOCK")
        };
        fb.fill_rect(Rect::new(bt_x, 4, 62, 18), bt_bg);
        fb.draw_rect(Rect::new(bt_x, 4, 62, 18), bt_fg);
        FontRenderer::draw_text(fb, bt_x + 3, 9, bt_txt, bt_fg, None);

        let au = crate::audio::current_state();
        let snd_x = sw.saturating_sub(128);
        let (snd_bg, snd_fg, snd_txt) = if !au.present {
            (Color::rgb(24, 26, 38), Color::LIGHT_GRAY, "SND:NO")
        } else if au.enabled {
            (Color::rgb(14, 48, 56), pal.accent, "SND:ON")
        } else {
            (Color::rgb(42, 26, 26), COLOR_AMBER, "SND:OF")
        };
        fb.fill_rect(Rect::new(snd_x, 4, 58, 18), snd_bg);
        fb.draw_rect(Rect::new(snd_x, 4, 58, 18), snd_fg);
        FontRenderer::draw_text(fb, snd_x + 5, 9, snd_txt, snd_fg, None);

        let pwr = crate::power::current_power_status();
        let pwr_x = sw.saturating_sub(66);
        let (pwr_bg, pwr_fg, pwr_txt) = if pwr.has_battery {
            (Color::rgb(16, 54, 42), COLOR_EMERALD, "BAT:OK")
        } else if pwr.acpi_found {
            (Color::rgb(16, 50, 40), COLOR_EMERALD, "PWR:AC")
        } else {
            (Color::rgb(36, 32, 20), COLOR_AMBER, "PWR:--")
        };
        fb.fill_rect(Rect::new(pwr_x, 4, 60, 18), pwr_bg);
        fb.draw_rect(Rect::new(pwr_x, 4, 60, 18), pwr_fg);
        FontRenderer::draw_text(fb, pwr_x + 6, 9, pwr_txt, pwr_fg, None);
    }

    pub fn draw_app_icon(fb: &mut Framebuffer, x: usize, y: usize, kind: usize, accent: Color) {
        match kind {
            0 => {
                // Terminal: frame + >_
                fb.fill_rect(Rect::new(x, y + 1, 14, 12), Color::rgb(10, 16, 28));
                fb.draw_rect(Rect::new(x, y + 1, 14, 12), accent);
                fb.set_pixel(x + 3, y + 4, COLOR_EMERALD);
                fb.set_pixel(x + 4, y + 5, COLOR_EMERALD);
                fb.set_pixel(x + 3, y + 6, COLOR_EMERALD);
                fb.draw_hline(x + 6, x + 11, y + 8, Color::WHITE);
            }
            1 => {
                // Firefox Lite: warm amber/orange outer ring + blue globe center
                let ffx = Color::rgb(249, 115, 22);
                fb.fill_rect(Rect::new(x + 2, y + 2, 10, 10), ffx);
                fb.fill_rect(Rect::new(x + 1, y + 4, 12, 6), ffx);
                fb.fill_rect(Rect::new(x + 4, y + 4, 6, 6), Color::rgb(56, 189, 248));
                fb.set_pixel(x + 5, y + 5, Color::WHITE);
            }
            2 => {
                // VFS Explorer: folder tab + document
                fb.fill_rect(Rect::new(x + 1, y + 2, 6, 3), Color::rgb(56, 189, 248));
                fb.fill_rect(Rect::new(x + 1, y + 4, 12, 8), Color::rgb(37, 99, 235));
                fb.draw_rect(Rect::new(x + 1, y + 4, 12, 8), Color::rgb(125, 211, 252));
                fb.draw_hline(x + 3, x + 11, y + 7, Color::WHITE);
            }
            3 => {
                // Sentinel Monitor: emerald shield + pulse
                fb.fill_rect(Rect::new(x + 2, y + 1, 10, 8), Color::rgb(16, 78, 54));
                fb.draw_rect(Rect::new(x + 2, y + 1, 10, 8), COLOR_EMERALD);
                fb.fill_rect(Rect::new(x + 4, y + 9, 6, 3), COLOR_EMERALD);
                fb.draw_hline(x + 4, x + 7, y + 5, Color::WHITE);
                fb.set_pixel(x + 7, y + 3, COLOR_CYAN);
                fb.set_pixel(x + 8, y + 6, COLOR_CYAN);
                fb.draw_hline(x + 9, x + 11, y + 5, Color::WHITE);
            }
            4 => {
                // Net Policy: globe nodes + link line
                fb.draw_rect(Rect::new(x + 2, y + 2, 10, 10), accent);
                fb.draw_hline(x + 2, x + 12, y + 7, accent);
                fb.draw_vline(x + 7, y + 2, y + 12, accent);
                fb.fill_rect(Rect::new(x + 6, y + 6, 3, 3), COLOR_AMBER);
            }
            5 => {
                // Settings: cog silhouette
                fb.fill_rect(Rect::new(x + 3, y + 3, 8, 8), Color::rgb(148, 163, 184));
                fb.fill_rect(Rect::new(x + 5, y + 1, 4, 12), accent);
                fb.fill_rect(Rect::new(x + 1, y + 5, 12, 4), accent);
                fb.fill_rect(Rect::new(x + 5, y + 5, 4, 4), Color::rgb(15, 23, 42));
            }
            _ => {
                // Auto-Tile: 2x2 split panes
                fb.draw_rect(Rect::new(x + 1, y + 2, 5, 5), COLOR_EMERALD);
                fb.draw_rect(Rect::new(x + 8, y + 2, 5, 5), accent);
                fb.draw_rect(Rect::new(x + 1, y + 8, 5, 4), accent);
                fb.draw_rect(Rect::new(x + 8, y + 8, 5, 4), Color::WHITE);
            }
        }
    }

    pub fn render_launcher(
        fb: &mut Framebuffer,
        query: &str,
        net_active: bool,
        auto_tiling: bool,
        ui_theme: u8,
    ) {
        let pal = theme_palette(ui_theme);
        let panel = Rect::new(10, 30, 312, 266);
        fb.fill_rect(panel, pal.win_bg);
        fb.draw_rect(panel, pal.accent);
        draw_hud_brackets(fb, Rect::new(8, 28, 316, 270), 10, pal.accent);

        FontRenderer::draw_text(fb, 20, 38, "NOVA APP & SEARCH PANEL", pal.accent, None);
        let search_box = Rect::new(20, 54, 292, 20);
        fb.fill_rect(search_box, pal.win_title_idle);
        fb.draw_rect(search_box, pal.bar_border);
        FontRenderer::draw_text(fb, 26, 60, "> ", COLOR_EMERALD, None);
        FontRenderer::draw_text(fb, 42, 60, query, Color::WHITE, None);
        let cx = 42 + query.len().min(30) * 8;
        FontRenderer::draw_text(fb, cx, 60, "_", pal.accent, None);

        let mut row = 0usize;
        for (app_idx, &(name, _pid, desc)) in LAUNCHER_APPS.iter().enumerate() {
            if !contains_ascii_ci(name, query) && !contains_ascii_ci(desc, query) {
                continue;
            }
            let ry = 82 + row * 28;
            let row_rect = Rect::new(20, ry, 292, 24);
            fb.fill_rect(row_rect, pal.win_title_focus);
            fb.draw_rect(row_rect, pal.bar_border);
            Self::draw_app_icon(fb, 26, ry + 5, app_idx, pal.accent);
            FontRenderer::draw_text(fb, 46, ry + 8, name, Color::WHITE, None);
            FontRenderer::draw_text(fb, 158, ry + 8, desc, Color::rgb(148, 174, 206), None);
            row += 1;
            if row >= 6 {
                break;
            }
        }

        let tile_rect = Rect::new(20, 256, 140, 30);
        fb.fill_rect(tile_rect, if auto_tiling { Color::rgb(16, 56, 44) } else { pal.win_title_idle });
        fb.draw_rect(tile_rect, if auto_tiling { COLOR_EMERALD } else { pal.bar_border });
        FontRenderer::draw_text(fb, 28, 267, if auto_tiling { "TILE: ON" } else { "TILE: OFF" }, Color::WHITE, None);

        let net_rect = Rect::new(172, 256, 140, 30);
        fb.fill_rect(net_rect, if net_active { Color::rgb(12, 56, 70) } else { Color::rgb(46, 32, 18) });
        fb.draw_rect(net_rect, if net_active { pal.accent } else { COLOR_AMBER });
        FontRenderer::draw_text(fb, 180, 267, if net_active { "NET: ACTIVE" } else { "NET: DORMANT" }, Color::WHITE, None);
    }

    pub fn render_window_controls(fb: &mut Framebuffer, win_x: usize, win_y: usize, win_w: usize, accent: Color) {
        draw_diamond_filled(fb, win_x + 14, win_y + 12, 4, accent);
        let min_x = win_x + win_w.saturating_sub(42);
        let cls_x = win_x + win_w.saturating_sub(22);
        fb.draw_rect(Rect::new(min_x, win_y + 5, 16, 14), Color::rgb(65, 80, 110));
        FontRenderer::draw_text(fb, min_x + 4, win_y + 8, "-", COLOR_AMBER, None);
        fb.draw_rect(Rect::new(cls_x, win_y + 5, 16, 14), Color::rgb(95, 55, 65));
        FontRenderer::draw_text(fb, cls_x + 4, win_y + 8, "X", COLOR_CORAL, None);
    }

    pub fn render_dock(fb: &mut Framebuffer, running_mask: u8, net_active: bool, auto_tiling: bool, ui_theme: u8) {
        let pal = theme_palette(ui_theme);
        let dr = dock_rect(fb.screen_width(), fb.screen_height());
        fb.fill_rect(dr, pal.dock_bg);
        fb.draw_rect(dr, pal.dock_border);
        draw_hud_brackets(
            fb,
            Rect::new(dr.x.saturating_sub(2), dr.y.saturating_sub(2), dr.width + 4, dr.height + 4),
            8,
            pal.accent,
        );

        let apps = [
            ("TERM", 0usize, pal.win_title_focus),
            ("VFS ", 2usize, pal.win_title_focus),
            ("MON ", 3usize, Color::rgb(14, 48, 38)),
            ("NET ", 4usize, if net_active { Color::rgb(14, 58, 72) } else { Color::rgb(52, 36, 16) }),
            ("FFX ", 1usize, Color::rgb(66, 30, 16)),
            ("SET ", 5usize, pal.win_title_focus),
            ("TILE", 6usize, if auto_tiling { Color::rgb(16, 62, 46) } else { pal.win_title_idle }),
        ];

        let slot_w = dr.width / apps.len();
        for (i, &(code, icon_kind, icon_bg)) in apps.iter().enumerate() {
            let icon_x = dr.x + i * slot_w + (slot_w - 56) / 2;
            let icon_y = dr.y + 4;
            let icon_rect = Rect::new(icon_x, icon_y, 56, 38);
            fb.fill_rect(icon_rect, icon_bg);
            fb.draw_rect(icon_rect, pal.bar_border);
            Self::draw_app_icon(fb, icon_x + 21, icon_y + 3, icon_kind, pal.accent);
            FontRenderer::draw_text(fb, icon_x + 12, icon_y + 24, code, Color::WHITE, None);

            if (running_mask & (1 << i)) != 0 {
                let dot_x = dr.x + i * slot_w + slot_w / 2;
                let dot_y = dr.y + dr.height - 6;
                let dot_col = if i == 6 && auto_tiling {
                    COLOR_EMERALD
                } else if i == 4 {
                    Color::rgb(249, 115, 22)
                } else {
                    pal.accent
                };
                draw_diamond_filled(fb, dot_x, dot_y, 3, dot_col);
            }
        }
    }
}

pub fn draw_hud_brackets(fb: &mut Framebuffer, r: Rect, arm: usize, color: Color) {
    if r.width < arm * 2 || r.height < arm * 2 {
        return;
    }
    let x1 = r.x + r.width - 1;
    let y1 = r.y + r.height - 1;
    for i in 0..arm {
        fb.set_pixel(r.x + i, r.y, color);
        fb.set_pixel(r.x, r.y + i, color);
        fb.set_pixel(x1 - i, r.y, color);
        fb.set_pixel(x1, r.y + i, color);
        fb.set_pixel(r.x + i, y1, color);
        fb.set_pixel(r.x, y1 - i, color);
        fb.set_pixel(x1 - i, y1, color);
        fb.set_pixel(x1, y1 - i, color);
    }
}

pub fn draw_diamond_filled(fb: &mut Framebuffer, cx: usize, cy: usize, radius: isize, color: Color) {
    let sw = fb.screen_width() as isize;
    let sh = fb.screen_height() as isize;
    for dy in -radius..=radius {
        let py = cy as isize + dy;
        if py < 0 || py >= sh {
            continue;
        }
        let span = radius - dy.abs();
        for dx in -span..=span {
            let px = cx as isize + dx;
            if px >= 0 && px < sw {
                fb.set_pixel(px as usize, py as usize, color);
            }
        }
    }
}
