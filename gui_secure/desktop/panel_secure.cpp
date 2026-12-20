#include "../include/gui_secure.hpp"

namespace nova::gui {

void PanelSecure::init() {
    active_pid_ = 1;
    vault_armed_ = true;
    sentinel_ok_ = true;
    net_active_ = false;
    risk_score_ = 0;
}

void PanelSecure::update_telemetry(
    nova_pid_t active_pid,
    bool vault_armed,
    bool sentinel_ok,
    uint32_t risk_score
) {
    active_pid_ = active_pid;
    vault_armed_ = vault_armed;
    sentinel_ok_ = sentinel_ok;
    risk_score_ = clamp_u32(risk_score, 0U, 100U);
}

void PanelSecure::set_network_active(bool active) {
    net_active_ = active;
}

void PanelSecure::set_hw_telemetry(
    uint32_t used_mb,
    uint32_t total_mb,
    bool acpi_ac,
    bool has_bat,
    bool audio_on,
    bool wifi_hw,
    bool bt_hw
) {
    ram_used_mb_ = used_mb;
    ram_total_mb_ = total_mb;
    acpi_ac_ = acpi_ac;
    has_battery_ = has_bat;
    audio_on_ = audio_on;
    wifi_hw_ = wifi_hw;
    bt_hw_ = bt_hw;
}

bool PanelSecure::is_launcher_hit(int32_t x, int32_t y) const {
    return is_trusted_zone(y) && x >= 4 && x < 64;
}

bool PanelSecure::is_snap_left_hit(int32_t x, int32_t y) const {
    return is_trusted_zone(y) && x >= 136 && x < 156;
}

bool PanelSecure::is_snap_right_hit(int32_t x, int32_t y) const {
    return is_trusted_zone(y) && x >= 158 && x < 178;
}

bool PanelSecure::is_snap_max_hit(int32_t x, int32_t y) const {
    return is_trusted_zone(y) && x >= 180 && x < 200;
}

bool PanelSecure::is_tile_toggle_hit(int32_t x, int32_t y) const {
    return is_trusted_zone(y) && x >= 204 && x < 276;
}

bool PanelSecure::is_bg_toggle_hit(int32_t x, int32_t y) const {
    return is_trusted_zone(y) && x >= 280 && x < 340;
}

bool PanelSecure::is_net_toggle_hit(int32_t x, int32_t y, uint32_t viewport_w) const {
    int32_t net_x = static_cast<int32_t>(viewport_w) - 368;
    return is_trusted_zone(y) && x >= net_x && x < net_x + 104;
}

Result<void> PanelSecure::render(VulkanRenderer& renderer, const char* active_title) const {
    return render(renderer, active_title, false, false, 0U);
}

Result<void> PanelSecure::render(
    VulkanRenderer& renderer,
    const char* active_title,
    bool auto_tiling,
    bool launcher_open,
    uint8_t wallpaper_id
) const {
    uint32_t vw = renderer.viewport_width();
    auto r1 = renderer.push_fill_rect(0, 0, vw, PANEL_HEIGHT, 0xFF090F1EU);
    if (r1.failed()) return r1;

    uint32_t trust_color = (risk_score_ <= 30U && vault_armed_ && sentinel_ok_)
        ? 0xFF38BDF8U
        : (risk_score_ <= 60U ? 0xFFF59E0BU : 0xFFEF4444U);
    auto r2 = renderer.push_fill_rect(0, 0, vw, 2U, trust_color);
    if (r2.failed()) return r2;

    auto r3 = renderer.push_fill_rect(0, static_cast<int32_t>(PANEL_HEIGHT - 1U), vw, 1U, 0xFF213356U);
    if (r3.failed()) return r3;

    /* Unified Hybrid Launcher button */
    (void)renderer.push_fill_rect(4, 4, 60U, 18U, launcher_open ? 0xFF0C3846U : 0xFF141C2CU);
    (void)renderer.push_draw_rect(4, 4, 60U, 18U, 0xFF00E5FFU);
    (void)renderer.push_diamond(13, 13, 4U, trust_color);
    auto r4 = renderer.push_label(22, 9, "NOVA", 0xFFFFFFFFU);
    if (r4.failed()) return r4;

    const char* title = (active_title != nullptr && active_title[0] != '\0') ? active_title : "DESKTOP";
    auto r5 = renderer.push_label(68, 9, title, 0xFF94A3B8U);
    if (r5.failed()) return r5;

    /* Hybrid Snap, Auto-Tiling & Wallpaper Controls */
    (void)renderer.push_fill_rect(136, 4, 20U, 18U, 0xFF141C2CU);
    (void)renderer.push_label(142, 9, "L", 0xFF00E5FFU);
    (void)renderer.push_fill_rect(158, 4, 20U, 18U, 0xFF141C2CU);
    (void)renderer.push_label(164, 9, "R", 0xFF00E5FFU);
    (void)renderer.push_fill_rect(180, 4, 20U, 18U, 0xFF141C2CU);
    (void)renderer.push_label(186, 9, "M", 0xFF00E5FFU);

    uint32_t tile_bg = auto_tiling ? 0xFF10382CU : 0xFF181E2CU;
    uint32_t tile_fg = auto_tiling ? 0xFF2ECC71U : 0xFFBDC3C7U;
    (void)renderer.push_fill_rect(204, 4, 72U, 18U, tile_bg);
    (void)renderer.push_draw_rect(204, 4, 72U, 18U, tile_fg);
    (void)renderer.push_label(208, 9, auto_tiling ? "TILE:ON" : "TILE:OFF", tile_fg);

    const char* bg_names[4] = {"BG:NGT", "BG:OCN", "BG:MAT", "BG:AUR"};
    (void)renderer.push_fill_rect(280, 4, 60U, 18U, 0xFF161E30U);
    (void)renderer.push_draw_rect(280, 4, 60U, 18U, 0xFF213356U);
    (void)renderer.push_label(286, 9, bg_names[wallpaper_id & 3U], 0xFF38BDF8U);

    /* Right Security & Hardware Telemetry Zone anchored cleanly from vw */
    const char* sec_label = (vault_armed_ && sentinel_ok_) ? "SEC:OK" : "SEC:ALT";
    (void)renderer.push_label(static_cast<int32_t>(vw) - 428, 9, sec_label, 0xFF2ECC71U);

    int32_t net_x = static_cast<int32_t>(vw) - 368;
    uint32_t net_bg = net_active_ ? 0xFF0D3B49U : 0xFF1E2230U;
    uint32_t net_fg = net_active_ ? 0xFF00E5FFU : 0xFFF59E0BU;
    (void)renderer.push_fill_rect(net_x, 4, 104U, 18U, net_bg);
    (void)renderer.push_draw_rect(net_x, 4, 104U, 18U, net_fg);
    const char* net_lbl = net_active_ ? "NET:ACTIVE" : "NET:DORMANT";
    auto r6 = renderer.push_label(net_x + 8, 9, net_lbl, net_fg);
    if (r6.failed()) return r6;

    auto r7 = renderer.push_label(static_cast<int32_t>(vw) - 256, 9, wifi_hw_ ? "WF:LOCK" : "WF:NOHW", 0xFF94A3B8U);
    if (r7.failed()) return r7;
    (void)renderer.push_label(static_cast<int32_t>(vw) - 188, 9, bt_hw_ ? "BT:LOCK" : "BT:NOHW", 0xFF94A3B8U);
    (void)renderer.push_label(static_cast<int32_t>(vw) - 120, 9, audio_on_ ? "SND:ON" : "SND:NO", 0xFF00E5FFU);
    (void)renderer.push_label(
        static_cast<int32_t>(vw) - 58,
        9,
        has_battery_ ? "BAT:OK" : (acpi_ac_ ? "PWR:AC" : "PWR:--"),
        0xFF2ECC71U
    );

    return Result<void>::success();
}

} // namespace nova::gui
