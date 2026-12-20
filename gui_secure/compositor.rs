use super::cursor::Cursor;
use super::framebuffer::{Framebuffer, MAX_FB_HEIGHT, MAX_FB_WIDTH, Rect, SCREEN_HEIGHT, SCREEN_WIDTH};
use super::hud_theme::{
    contains_ascii_ci, dock_rect, LAUNCHER_APPS, MENU_BAR_HEIGHT, NovaHudTheme,
};
use super::surface::{Surface, SurfaceId};
use crate::spinlock::Spinlock;

pub const MAX_SURFACES: usize = 8;
pub const WS_X: usize = 8;
pub const WS_Y: usize = MENU_BAR_HEIGHT + 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapMode {
    LeftHalf,
    RightHalf,
    Maximize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickAction {
    None,
    WindowFocused(SurfaceId),
    WindowClosed(SurfaceId),
    WindowMinimized(SurfaceId),
    TitlebarDragStart(SurfaceId, usize, usize),
    ResizeStart(SurfaceId),
    DockAppToggled(usize),
    NetworkPolicyToggled(bool),
    LauncherToggled(bool),
    LauncherAppSelected(u64),
    SnapApplied(SnapMode),
    AutoTileToggled(bool),
    VfsEntrySelected(usize),
    WallpaperChanged(u8),
    ThemeChanged(u8),
    ResolutionRequested(usize, usize),
    SettingsTabChanged(usize),
    BrowserProbeRequested(u8),
}

pub struct Compositor {
    pub surfaces: [Option<Surface>; MAX_SURFACES],
    pub surface_cnt: usize,
    pub focused_id: Option<SurfaceId>,
    pub screen_w: usize,
    pub screen_h: usize,
    pub mouse_x: usize,
    pub mouse_y: usize,
    pub mouse_visible: bool,
    pub dragging: Option<(SurfaceId, usize, usize)>,
    pub resizing: Option<(SurfaceId, usize, usize, usize, usize)>,
    pub auto_tiling: bool,
    pub launcher_open: bool,
    pub launcher_query: [u8; 24],
    pub launcher_query_len: usize,
    pub vfs_selected: usize,
    pub wallpaper_id: u8,
    pub ui_theme: u8,
    pub dock_visible: bool,
    pub settings_tab: usize,
}

impl Compositor {
    pub const fn new() -> Self {
        Self {
            surfaces: [const { None }; MAX_SURFACES],
            surface_cnt: 0,
            focused_id: None,
            screen_w: SCREEN_WIDTH,
            screen_h: SCREEN_HEIGHT,
            mouse_x: SCREEN_WIDTH / 2,
            mouse_y: SCREEN_HEIGHT / 2,
            mouse_visible: true,
            dragging: None,
            resizing: None,
            auto_tiling: false,
            launcher_open: false,
            launcher_query: [0u8; 24],
            launcher_query_len: 0,
            vfs_selected: 1,
            wallpaper_id: 0,
            ui_theme: 0,
            dock_visible: true,
            settings_tab: 0,
        }
    }

    pub fn reset(&mut self) {
        self.surfaces = [const { None }; MAX_SURFACES];
        self.surface_cnt = 0;
        self.focused_id = None;
        self.screen_w = SCREEN_WIDTH;
        self.screen_h = SCREEN_HEIGHT;
        self.mouse_x = SCREEN_WIDTH / 2;
        self.mouse_y = SCREEN_HEIGHT / 2;
        self.mouse_visible = true;
        self.dragging = None;
        self.resizing = None;
        self.auto_tiling = false;
        self.launcher_open = false;
        self.launcher_query = [0u8; 24];
        self.launcher_query_len = 0;
        self.vfs_selected = 1;
        self.wallpaper_id = 0;
        self.ui_theme = 0;
        self.dock_visible = true;
        self.settings_tab = 0;
    }

    pub fn workspace_bounds(&self) -> (usize, usize, usize, usize) {
        let dr = dock_rect(self.screen_w, self.screen_h);
        let ws_w = self.screen_w.saturating_sub(16);
        let bottom_lim = if self.dock_visible { dr.y } else { self.screen_h };
        let ws_h = bottom_lim.saturating_sub(WS_Y + 8);
        (WS_X, WS_Y, ws_w, ws_h)
    }

    pub fn resize_viewport(&mut self, new_w: usize, new_h: usize) {
        let old_w = self.screen_w.max(1);
        let old_h = self.screen_h.max(1);
        let nw = new_w.clamp(640, MAX_FB_WIDTH);
        let nh = new_h.clamp(480, MAX_FB_HEIGHT);
        self.screen_w = nw;
        self.screen_h = nh;
        self.mouse_x = (self.mouse_x * nw / old_w).min(nw - 1);
        self.mouse_y = (self.mouse_y * nh / old_h).min(nh - 1);

        let dr = dock_rect(nw, nh);
        let max_bottom = dr.y.saturating_sub(4);

        for slot in self.surfaces.iter_mut() {
            if let Some(s) = slot {
                let nx = (s.bounds.x * nw) / old_w;
                let ny = (s.bounds.y * nh) / old_h;
                let nsw = ((s.bounds.width * nw) / old_w).clamp(180, nw);
                let nsh = ((s.bounds.height * nh) / old_h).clamp(120, max_bottom.saturating_sub(WS_Y).max(120));
                s.bounds.width = nsw;
                s.bounds.height = nsh;
                s.bounds.x = nx.min(nw.saturating_sub(nsw));
                s.bounds.y = ny.clamp(MENU_BAR_HEIGHT, max_bottom.saturating_sub(nsh).max(MENU_BAR_HEIGHT));
            }
        }

        if self.auto_tiling {
            self.apply_auto_tiling();
        }
    }

    pub fn cycle_wallpaper(&mut self) -> u8 {
        self.wallpaper_id = (self.wallpaper_id + 1) % 4;
        self.wallpaper_id
    }

    pub fn cycle_theme(&mut self) -> u8 {
        self.ui_theme = (self.ui_theme + 1) % 3;
        self.ui_theme
    }

    pub fn launcher_query_str(&self) -> &str {
        core::str::from_utf8(&self.launcher_query[..self.launcher_query_len]).unwrap_or("")
    }

    pub fn launcher_append_char(&mut self, ch: u8) {
        if self.launcher_query_len < self.launcher_query.len() {
            self.launcher_query[self.launcher_query_len] = ch;
            self.launcher_query_len += 1;
        }
    }

    pub fn launcher_backspace(&mut self) {
        if self.launcher_query_len > 0 {
            self.launcher_query_len -= 1;
            self.launcher_query[self.launcher_query_len] = 0;
        }
    }

    pub fn launcher_clear(&mut self) {
        self.launcher_query = [0u8; 24];
        self.launcher_query_len = 0;
    }

    pub fn launcher_activate_top(&mut self) -> Option<u64> {
        let q = self.launcher_query_str();
        let mut target_pid = None;
        for &(name, pid, desc) in &LAUNCHER_APPS {
            if contains_ascii_ci(name, q) || contains_ascii_ci(desc, q) {
                target_pid = Some(pid);
                break;
            }
        }
        if let Some(pid) = target_pid {
            self.open_or_focus_pid(pid);
            self.launcher_open = false;
            self.launcher_clear();
        }
        target_pid
    }

    pub fn create_surface(
        &mut self,
        owner_pid: u64,
        bounds: Rect,
        title: &'static str,
    ) -> Option<SurfaceId> {
        if self.surface_cnt >= MAX_SURFACES {
            return None;
        }
        let id = (self.surface_cnt + 1) as u32;
        let safe_w = bounds.width.clamp(180, self.screen_w);
        let safe_h = bounds.height.clamp(120, self.screen_h - MENU_BAR_HEIGHT);
        let safe_x = bounds.x.min(self.screen_w.saturating_sub(safe_w));
        let safe_y = bounds.y.clamp(MENU_BAR_HEIGHT, self.screen_h.saturating_sub(safe_h));
        let safe_bounds = Rect::new(safe_x, safe_y, safe_w, safe_h);

        let mut surf = Surface::new(id, owner_pid, safe_bounds, title);
        surf.z_order = self.surface_cnt as u32;
        self.surfaces[self.surface_cnt] = Some(surf);
        self.surface_cnt += 1;
        self.focused_id = Some(SurfaceId(id));
        Some(SurfaceId(id))
    }

    pub fn set_surface_visible(&mut self, pid: u64, visible: bool) {
        let mut target = None;
        for slot in self.surfaces.iter_mut() {
            if let Some(s) = slot {
                if s.owner_pid == pid {
                    s.visible = visible;
                    if visible {
                        target = Some(s.id);
                    }
                    break;
                }
            }
        }
        if let Some(id) = target {
            self.bring_to_front(id);
        }
        if self.auto_tiling {
            self.apply_auto_tiling();
        }
    }

    pub fn open_or_focus_pid(&mut self, pid: u64) {
        self.set_surface_visible(pid, true);
    }

    pub fn close_focused(&mut self) {
        if let Some(fid) = self.focused_id {
            if let Some(s) = self.get_surface_mut(fid) {
                s.visible = false;
            }
            if self.auto_tiling {
                self.apply_auto_tiling();
            }
            self.focus_next();
        }
    }

    pub fn get_surface_mut(&mut self, id: SurfaceId) -> Option<&mut Surface> {
        for slot in self.surfaces.iter_mut() {
            if let Some(s) = slot {
                if s.id == id {
                    return Some(s);
                }
            }
        }
        None
    }

    pub fn hit_test(&self, x: usize, y: usize) -> Option<SurfaceId> {
        for i in (0..self.surface_cnt).rev() {
            if let Some(surf) = self.surfaces[i] {
                if surf.visible && surf.bounds.contains(x, y) {
                    return Some(surf.id);
                }
            }
        }
        None
    }

    pub fn bring_to_front(&mut self, id: SurfaceId) {
        let mut target_idx = None;
        for (i, slot) in self.surfaces.iter().enumerate() {
            if let Some(surf) = slot {
                if surf.id == id {
                    target_idx = Some(i);
                    break;
                }
            }
        }
        if let Some(idx) = target_idx {
            if idx == self.surface_cnt.saturating_sub(1) {
                self.focused_id = Some(id);
                return;
            }
            let target_surf = self.surfaces[idx].take();
            for i in idx..self.surfaces.len() - 1 {
                self.surfaces[i] = self.surfaces[i + 1].take();
            }
            let last_idx = self.surface_cnt.saturating_sub(1);
            self.surfaces[last_idx] = target_surf;
            self.focused_id = Some(id);
        }
    }

    pub fn focus_next(&mut self) {
        if self.surface_cnt == 0 {
            return;
        }
        for i in 0..self.surface_cnt {
            if let Some(s) = self.surfaces[i] {
                if s.visible && self.focused_id != Some(s.id) {
                    self.bring_to_front(s.id);
                    return;
                }
            }
        }
    }

    pub fn snap_focused(&mut self, mode: SnapMode) {
        let Some(fid) = self.focused_id else { return; };
        let (ws_x, ws_y, ws_w, ws_h) = self.workspace_bounds();
        let half_w = ws_w.saturating_sub(8) / 2;
        let rect = match mode {
            SnapMode::LeftHalf => Rect::new(ws_x, ws_y, half_w, ws_h),
            SnapMode::RightHalf => Rect::new(ws_x + half_w + 8, ws_y, half_w, ws_h),
            SnapMode::Maximize => Rect::new(ws_x, ws_y, ws_w, ws_h),
        };
        if let Some(s) = self.get_surface_mut(fid) {
            s.visible = true;
            s.bounds = rect;
        }
    }

    pub fn apply_auto_tiling(&mut self) {
        let mut vis_ids = [SurfaceId(0); MAX_SURFACES];
        let mut vis_cnt = 0usize;
        for i in (0..self.surface_cnt).rev() {
            if let Some(s) = self.surfaces[i] {
                if s.visible && vis_cnt < MAX_SURFACES {
                    vis_ids[vis_cnt] = s.id;
                    vis_cnt += 1;
                }
            }
        }
        if vis_cnt == 0 {
            return;
        }
        let (ws_x, ws_y, ws_w, ws_h) = self.workspace_bounds();
        if vis_cnt == 1 {
            if let Some(s) = self.get_surface_mut(vis_ids[0]) {
                s.bounds = Rect::new(ws_x, ws_y, ws_w, ws_h);
            }
            return;
        }
        let gap = 8usize;
        let left_w = ws_w.saturating_sub(gap) / 2;
        let right_x = ws_x + left_w + gap;
        let right_w = ws_w.saturating_sub(left_w + gap);

        if let Some(master) = self.get_surface_mut(vis_ids[0]) {
            master.bounds = Rect::new(ws_x, ws_y, left_w, ws_h);
        }
        let stack_cnt = vis_cnt - 1;
        let cell_h = ws_h.saturating_sub(gap * (stack_cnt - 1)) / stack_cnt;
        for idx in 0..stack_cnt {
            let cy = ws_y + idx * (cell_h + gap);
            let ch = if idx + 1 == stack_cnt {
                (ws_y + ws_h).saturating_sub(cy)
            } else {
                cell_h
            };
            if let Some(slave) = self.get_surface_mut(vis_ids[idx + 1]) {
                slave.bounds = Rect::new(right_x, cy, right_w, ch.max(120));
            }
        }
    }

    pub fn toggle_auto_tiling(&mut self) -> bool {
        self.auto_tiling = !self.auto_tiling;
        if self.auto_tiling {
            self.apply_auto_tiling();
        }
        self.auto_tiling
    }

    pub fn handle_mouse_click(&mut self, x: usize, y: usize) -> ClickAction {
        self.mouse_x = x.min(self.screen_w - 1);
        self.mouse_y = y.min(self.screen_h - 1);

        if y < MENU_BAR_HEIGHT {
            if x >= 4 && x < 60 {
                self.launcher_open = !self.launcher_open;
                if !self.launcher_open {
                    self.launcher_clear();
                }
                return ClickAction::LauncherToggled(self.launcher_open);
            }
            if x >= 126 && x < 144 {
                self.snap_focused(SnapMode::LeftHalf);
                return ClickAction::SnapApplied(SnapMode::LeftHalf);
            }
            if x >= 146 && x < 164 {
                self.snap_focused(SnapMode::RightHalf);
                return ClickAction::SnapApplied(SnapMode::RightHalf);
            }
            if x >= 166 && x < 184 {
                self.snap_focused(SnapMode::Maximize);
                return ClickAction::SnapApplied(SnapMode::Maximize);
            }
            if x >= 188 && x < 248 {
                let on = self.toggle_auto_tiling();
                return ClickAction::AutoTileToggled(on);
            }
            if x >= 252 && x < 308 {
                let bg = self.cycle_wallpaper();
                return ClickAction::WallpaperChanged(bg);
            }
            if x >= 312 && x < 370 {
                let thm = self.cycle_theme();
                return ClickAction::ThemeChanged(thm);
            }
            let net_x = self.screen_w.saturating_sub(360);
            if x >= net_x && x < net_x + 96 {
                let next = !crate::pci::is_network_active();
                let _ = crate::pci::set_network_on_demand(next);
                return ClickAction::NetworkPolicyToggled(next);
            }
            let wf_x = self.screen_w.saturating_sub(260);
            if x >= wf_x && x < wf_x + 62 {
                let _ = crate::wireless::toggle_wifi_on_demand();
                return ClickAction::None;
            }
            let bt_x = self.screen_w.saturating_sub(194);
            if x >= bt_x && x < bt_x + 62 {
                let _ = crate::wireless::toggle_bluetooth_on_demand();
                return ClickAction::None;
            }
            let snd_x = self.screen_w.saturating_sub(128);
            if x >= snd_x && x < snd_x + 58 {
                let _ = crate::audio::play_chime();
                return ClickAction::None;
            }
            let pwr_x = self.screen_w.saturating_sub(66);
            if x >= pwr_x && x < pwr_x + 60 {
                self.settings_tab = 2;
                self.open_or_focus_pid(100);
                return ClickAction::SettingsTabChanged(2);
            }
            return ClickAction::None;
        }

        if self.launcher_open {
            if x >= 10 && x < 322 && y >= 30 && y < 296 {
                if x >= 20 && x < 312 && y >= 82 && y < 250 {
                    let target_row = (y - 82) / 28;
                    let q = self.launcher_query_str();
                    let mut matched_idx = 0usize;
                    let mut picked_pid = None;
                    for &(name, pid, desc) in &LAUNCHER_APPS {
                        if !contains_ascii_ci(name, q) && !contains_ascii_ci(desc, q) {
                            continue;
                        }
                        if matched_idx == target_row {
                            picked_pid = Some(pid);
                            break;
                        }
                        matched_idx += 1;
                    }
                    if let Some(pid) = picked_pid {
                        self.open_or_focus_pid(pid);
                        self.launcher_open = false;
                        self.launcher_clear();
                        return ClickAction::LauncherAppSelected(pid);
                    }
                }
                if y >= 256 && y < 286 {
                    if x >= 20 && x < 160 {
                        let on = self.toggle_auto_tiling();
                        return ClickAction::AutoTileToggled(on);
                    }
                    if x >= 172 && x < 312 {
                        let next = !crate::pci::is_network_active();
                        let _ = crate::pci::set_network_on_demand(next);
                        return ClickAction::NetworkPolicyToggled(next);
                    }
                }
                return ClickAction::None;
            }
            self.launcher_open = false;
            self.launcher_clear();
        }

        if self.dock_visible {
            let dr = dock_rect(self.screen_w, self.screen_h);
            if dr.contains(x, y) {
                let slot = ((x - dr.x) * 7) / dr.width;
                return self.handle_dock_click(slot);
            }
        }

        for i in (0..self.surface_cnt).rev() {
            if let Some(surf) = self.surfaces[i] {
                if !surf.visible {
                    continue;
                }

                if surf.is_close_button(x, y) || surf.is_minimize_button(x, y) {
                    let is_close = surf.is_close_button(x, y);
                    let id = surf.id;
                    if let Some(s) = self.get_surface_mut(id) {
                        s.visible = false;
                    }
                    if self.auto_tiling {
                        self.apply_auto_tiling();
                    }
                    return if is_close {
                        ClickAction::WindowClosed(id)
                    } else {
                        ClickAction::WindowMinimized(id)
                    };
                }

                if surf.is_resize_grip(x, y) {
                    let id = surf.id;
                    self.bring_to_front(id);
                    self.resizing = Some((id, x, y, surf.bounds.width, surf.bounds.height));
                    return ClickAction::ResizeStart(id);
                }

                if surf.is_titlebar(x, y) {
                    let id = surf.id;
                    self.bring_to_front(id);
                    let off_x = x.saturating_sub(surf.bounds.x);
                    let off_y = y.saturating_sub(surf.bounds.y);
                    self.dragging = Some((id, off_x, off_y));
                    return ClickAction::TitlebarDragStart(id, off_x, off_y);
                }

                if surf.bounds.contains(x, y) {
                    let id = surf.id;
                    let rel_x = x - surf.bounds.x;
                    let rel_y = y - surf.bounds.y;
                    self.bring_to_front(id);

                    if surf.owner_pid == 201 && rel_y >= 50 && rel_y < 130 {
                        let row = (rel_y - 50) / 20;
                        if row < 4 {
                            self.vfs_selected = row;
                            return ClickAction::VfsEntrySelected(row);
                        }
                    }

                    if surf.owner_pid == 300
                        && rel_x >= 14
                        && rel_x < 198
                        && rel_y >= 176
                        && rel_y < 200
                    {
                        let next = !crate::pci::is_network_active();
                        let _ = crate::pci::set_network_on_demand(next);
                        return ClickAction::NetworkPolicyToggled(next);
                    }

                    if surf.owner_pid == 205 && rel_y >= 198 && rel_y < 224 {
                        if rel_x >= 14 && rel_x < 138 {
                            return ClickAction::BrowserProbeRequested(1); // YouTube trial
                        }
                        if rel_x >= 144 && rel_x < 268 {
                            return ClickAction::BrowserProbeRequested(2); // HTTP:80 probe
                        }
                        if rel_x >= 274 && rel_x < 390 {
                            let next = !crate::pci::is_network_active();
                            let _ = crate::pci::set_network_on_demand(next);
                            return ClickAction::NetworkPolicyToggled(next);
                        }
                    }

                    /* Advanced Settings (PID 100): 4 tabs + Wallpaper + Resolution + NET + Auto-Tile */
                    if surf.owner_pid == 100 {
                        if rel_y >= 30 && rel_y < 52 && rel_x >= 12 {
                            let tab = (rel_x - 12) / 86;
                            if tab < 4 {
                                self.settings_tab = tab;
                                return ClickAction::SettingsTabChanged(tab);
                            }
                        }
                        if self.settings_tab == 0 && rel_y >= 164 && rel_y < 190 {
                            if rel_x >= 14 && rel_x < 198 {
                                let next = !crate::pci::is_network_active();
                                let _ = crate::pci::set_network_on_demand(next);
                                return ClickAction::NetworkPolicyToggled(next);
                            }
                            if rel_x >= 204 && rel_x < 296 {
                                let _ = crate::wireless::toggle_wifi_on_demand();
                                return ClickAction::None;
                            }
                            if rel_x >= 302 && rel_x < 390 {
                                let _ = crate::wireless::toggle_bluetooth_on_demand();
                                return ClickAction::None;
                            }
                        }
                        if self.settings_tab == 2 && rel_y >= 164 && rel_y < 190 {
                            if rel_x >= 14 && rel_x < 180 {
                                let _ = crate::audio::play_chime();
                                return ClickAction::None;
                            }
                            if rel_x >= 188 && rel_x < 320 {
                                let _ = crate::audio::toggle_audio_enabled();
                                return ClickAction::None;
                            }
                        }
                        if self.settings_tab == 3 {
                            if rel_y >= 74 && rel_y < 100 && rel_x >= 14 {
                                let idx = (rel_x - 14) / 86;
                                if idx < 4 {
                                    self.wallpaper_id = idx as u8;
                                    return ClickAction::WallpaperChanged(self.wallpaper_id);
                                }
                            }
                            if rel_y >= 124 && rel_y < 150 && rel_x >= 14 {
                                let idx = (rel_x - 14) / 112;
                                match idx {
                                    0 => return ClickAction::ResolutionRequested(800, 600),
                                    1 => return ClickAction::ResolutionRequested(1024, 768),
                                    2 => return ClickAction::ResolutionRequested(1280, 720),
                                    _ => {}
                                }
                            }
                            if rel_y >= 164 && rel_y < 190 {
                                if rel_x >= 14 && rel_x < 140 {
                                    let on = self.toggle_auto_tiling();
                                    return ClickAction::AutoTileToggled(on);
                                }
                                if rel_x >= 146 && rel_x < 268 {
                                    let thm = self.cycle_theme();
                                    return ClickAction::ThemeChanged(thm);
                                }
                                if rel_x >= 274 && rel_x < 390 {
                                    self.dock_visible = !self.dock_visible;
                                    if self.auto_tiling {
                                        self.apply_auto_tiling();
                                    }
                                    return ClickAction::None;
                                }
                            }
                        }
                    }

                    return ClickAction::WindowFocused(id);
                }
            }
        }

        self.dragging = None;
        self.resizing = None;
        ClickAction::None
    }

    fn handle_dock_click(&mut self, slot: usize) -> ClickAction {
        if slot == 6 {
            let on = self.toggle_auto_tiling();
            return ClickAction::AutoTileToggled(on);
        }
        let target_pid = match slot {
            0 => 203,
            1 => 201,
            2 => 300,
            3 => 204,
            4 => 205,
            5 => 100,
            _ => 0,
        };

        if target_pid > 0 {
            let mut found_id = None;
            let mut now_visible = true;
            for slot_item in self.surfaces.iter_mut() {
                if let Some(surf) = slot_item {
                    if surf.owner_pid == target_pid {
                        surf.visible = !surf.visible;
                        now_visible = surf.visible;
                        found_id = Some(surf.id);
                        break;
                    }
                }
            }
            if let Some(id) = found_id {
                if now_visible {
                    self.bring_to_front(id);
                }
                if self.auto_tiling {
                    self.apply_auto_tiling();
                }
                return ClickAction::DockAppToggled(slot);
            }
        }
        ClickAction::None
    }

    pub fn handle_mouse_move(&mut self, x: usize, y: usize) {
        self.mouse_x = x.min(self.screen_w.saturating_sub(1));
        self.mouse_y = y.min(self.screen_h.saturating_sub(1));
        let sw = self.screen_w;
        let dr = dock_rect(self.screen_w, self.screen_h);

        if let Some((id, sx, sy, orig_w, orig_h)) = self.resizing {
            let mx = self.mouse_x;
            let my = self.mouse_y;
            if let Some(surf) = self.get_surface_mut(id) {
                let max_w = sw.saturating_sub(surf.bounds.x);
                let max_h = dr.y.saturating_sub(surf.bounds.y + 4);
                let new_w = if mx >= sx {
                    orig_w.saturating_add(mx - sx)
                } else {
                    orig_w.saturating_sub(sx - mx)
                };
                let new_h = if my >= sy {
                    orig_h.saturating_add(my - sy)
                } else {
                    orig_h.saturating_sub(sy - my)
                };
                surf.bounds.width = new_w.clamp(180, max_w.max(180));
                surf.bounds.height = new_h.clamp(120, max_h.max(120));
            }
            return;
        }

        if let Some((id, off_x, off_y)) = self.dragging {
            let new_x = self.mouse_x.saturating_sub(off_x);
            let new_y = self.mouse_y.saturating_sub(off_y).clamp(MENU_BAR_HEIGHT, self.screen_h.saturating_sub(64));

            if let Some(surf) = self.get_surface_mut(id) {
                let max_x = sw.saturating_sub(surf.bounds.width);
                surf.bounds.x = new_x.min(max_x);
                surf.bounds.y = new_y;
            }
        }
    }

    pub fn set_mouse_position(&mut self, x: usize, y: usize) {
        self.handle_mouse_move(x, y);
    }

    pub fn handle_mouse_up(&mut self) {
        if self.dragging.is_some() {
            if self.mouse_x <= 12 {
                self.snap_focused(SnapMode::LeftHalf);
            } else if self.mouse_x >= self.screen_w.saturating_sub(12) {
                self.snap_focused(SnapMode::RightHalf);
            } else if self.mouse_y <= MENU_BAR_HEIGHT + 6 {
                self.snap_focused(SnapMode::Maximize);
            }
        }
        self.dragging = None;
        self.resizing = None;
    }

    pub fn composite_scene_with<F>(&self, fb: &mut Framebuffer, mut render_content: F)
    where
        F: FnMut(&Self, &Surface, &mut Framebuffer),
    {
        let net_active = crate::pci::is_network_active();
        NovaHudTheme::render_wallpaper(fb, self.wallpaper_id);

        for slot in self.surfaces.iter() {
            if let Some(surf) = slot {
                if surf.visible {
                    let is_focused = self.focused_id == Some(surf.id);
                    surf.render_frame_themed(fb, is_focused, net_active, self.ui_theme);
                    render_content(self, surf, fb);
                }
            }
        }

        let mut running_mask = 0u8;
        for slot in self.surfaces.iter() {
            if let Some(surf) = slot {
                if surf.visible {
                    match surf.owner_pid {
                        203 => running_mask |= 1 << 0,
                        201 => running_mask |= 1 << 1,
                        300 => running_mask |= 1 << 2,
                        204 => running_mask |= 1 << 3,
                        205 => running_mask |= 1 << 4,
                        100 => running_mask |= 1 << 5,
                        _ => {}
                    }
                }
            }
        }
        if self.auto_tiling {
            running_mask |= 1 << 6;
        }
        if self.dock_visible {
            NovaHudTheme::render_dock(fb, running_mask, net_active, self.auto_tiling, self.ui_theme);
        }

        if self.launcher_open {
            NovaHudTheme::render_launcher(fb, self.launcher_query_str(), net_active, self.auto_tiling, self.ui_theme);
        }

        let active_title = if let Some(id) = self.focused_id {
            let mut name = "NOVA HUD";
            for slot in self.surfaces.iter() {
                if let Some(surf) = slot {
                    if surf.id == id {
                        name = surf.title;
                        break;
                    }
                }
            }
            name
        } else {
            "NOVA HUD"
        };
        NovaHudTheme::render_menu_bar(
            fb,
            active_title,
            net_active,
            self.auto_tiling,
            self.launcher_open,
            self.wallpaper_id,
            self.ui_theme,
        );
    }

    pub fn composite_scene(&self, fb: &mut Framebuffer) {
        self.composite_scene_with(fb, |_, _, _| {});
    }

    pub fn composite_cursor(&self, fb: &mut Framebuffer) {
        if self.mouse_visible {
            Cursor::render(fb, self.mouse_x, self.mouse_y);
        }
    }

    pub fn composite(&self, fb: &mut Framebuffer) {
        self.composite_scene(fb);
        self.composite_cursor(fb);
    }
}

pub static GLOBAL_COMPOSITOR: Spinlock<Compositor> = Spinlock::new(Compositor::new());
