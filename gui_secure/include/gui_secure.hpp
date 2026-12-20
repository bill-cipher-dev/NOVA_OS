#ifndef NOVA_GUI_SECURE_HPP
#define NOVA_GUI_SECURE_HPP

#include "../../include/types.h"
#include "../../include/syscalls.h"
#include "../../include/error_handling.hpp"

namespace nova::gui {

constexpr uint32_t SCREEN_WIDTH  = 800U;
constexpr uint32_t SCREEN_HEIGHT = 600U;
constexpr uint32_t MIN_FB_WIDTH  = 640U;
constexpr uint32_t MIN_FB_HEIGHT = 480U;
constexpr uint32_t MAX_FB_WIDTH  = 1280U;
constexpr uint32_t MAX_FB_HEIGHT = 768U;
constexpr uint32_t PANEL_HEIGHT  = 26U;
constexpr uint32_t DOCK_HEIGHT   = 50U;
constexpr uint32_t MIN_WIN_W     = 160U;
constexpr uint32_t MIN_WIN_H     = 100U;
constexpr size_t   MAX_SURFACES  = 8U;
constexpr size_t   MAX_DRAW_CMDS = 320U;
constexpr size_t   TITLE_MAX_LEN = 32U;

inline int32_t clamp_i32(int32_t v, int32_t lo, int32_t hi) {
    if (v < lo) return lo;
    if (v > hi) return hi;
    return v;
}

inline uint32_t clamp_u32(uint32_t v, uint32_t lo, uint32_t hi) {
    if (v < lo) return lo;
    if (v > hi) return hi;
    return v;
}

/* Guard float scaling against IEEE-754 NaN, Inf, zero, and out-of-range factors */
inline float sanitize_scale(float s) {
    if (s != s) return 1.0f;
    if (s < 0.5f) return 0.5f;
    if (s > 4.0f) return 4.0f;
    return s;
}

inline uint32_t scale_dim_safe(uint32_t dim, float scale, uint32_t min_v, uint32_t max_v) {
    float safe = sanitize_scale(scale);
    float raw = static_cast<float>(dim) * safe;
    if (raw != raw || raw < static_cast<float>(min_v)) return min_v;
    if (raw > static_cast<float>(max_v)) return max_v;
    return static_cast<uint32_t>(raw);
}

struct SurfaceSlot {
    bool                in_use;
    uint32_t            generation;
    nova_pid_t          owner_pid;
    nova_capid_t        owner_cap;
    nova_surface_desc_t desc;
    char                title[TITLE_MAX_LEN];
};

enum class RenderCmdType : uint8_t {
    Clear = 0,
    FillRect = 1,
    DrawRect = 2,
    DrawCircle = 3,
    DrawLabel = 4,
    DrawGrid = 5,
    DrawHudBrackets = 6,
    DrawDiamond = 7,
};

struct DirtyRect {
    int32_t  x;
    int32_t  y;
    uint32_t w;
    uint32_t h;
    bool     valid;
};

enum class SnapMode : uint8_t {
    LeftHalf = 0,
    RightHalf = 1,
    Maximize = 2,
};

struct RenderCommand {
    RenderCmdType type;
    int32_t       x;
    int32_t       y;
    uint32_t      w;
    uint32_t      h;
    uint32_t      color;
    char          text[TITLE_MAX_LEN];
};

class VulkanRenderer {
public:
    void reset();
    Result<void> begin_render_pass(uint32_t clear_color);
    Result<void> push_grid(uint32_t step, uint32_t color);
    Result<void> push_fill_rect(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t color);
    Result<void> push_draw_rect(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t color);
    Result<void> push_hud_brackets(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t arm, uint32_t color);
    Result<void> push_diamond(int32_t cx, int32_t cy, uint32_t radius, uint32_t color);
    Result<void> push_draw_circle(int32_t cx, int32_t cy, uint32_t radius, uint32_t color);
    Result<void> push_label(int32_t x, int32_t y, const char* text, uint32_t color);
    Result<void> submit_and_present();
    void commit_scene();
    Result<void> resize_viewport(uint32_t new_w, uint32_t new_h, float scale);
    Result<void> render_cursor_only(int32_t old_x, int32_t old_y, int32_t new_x, int32_t new_y, uint32_t cursor_color);

    size_t command_count() const { return cmd_count_; }
    uint32_t frame_counter() const { return frame_id_; }
    uint32_t viewport_width() const { return viewport_w_; }
    uint32_t viewport_height() const { return viewport_h_; }
    const DirtyRect& dirty_rect() const { return last_dirty_; }
    uint32_t sample_pixel(uint32_t x, uint32_t y) const;

private:
    void exec_fill_rect(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t color);
    void exec_draw_rect(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t color);
    void exec_draw_circle(int32_t cx, int32_t cy, uint32_t radius, uint32_t color);
    void exec_draw_grid(uint32_t step, uint32_t color);
    void exec_draw_hud_brackets(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t arm, uint32_t color);
    void exec_draw_diamond(int32_t cx, int32_t cy, uint32_t radius, uint32_t color);
    void set_pixel_safe(int32_t x, int32_t y, uint32_t color);
    void mark_dirty(int32_t x, int32_t y, uint32_t w, uint32_t h);
    void restore_rect_from_scene(int32_t x, int32_t y, uint32_t w, uint32_t h);

    RenderCommand cmds_[MAX_DRAW_CMDS];
    size_t        cmd_count_ = 0;
    uint32_t      frame_id_  = 0;
    uint32_t      viewport_w_= SCREEN_WIDTH;
    uint32_t      viewport_h_= SCREEN_HEIGHT;
    bool          pass_open_ = false;
    bool          scene_committed_ = false;
    DirtyRect     last_dirty_ = {0, 0, 0U, 0U, false};
    uint32_t      backbuffer_[MAX_FB_WIDTH * MAX_FB_HEIGHT];
    uint32_t      scene_buffer_[MAX_FB_WIDTH * MAX_FB_HEIGHT];
};

class Compositor {
public:
    void init();
    Result<uint32_t> create_surface(
        nova_pid_t owner_pid,
        nova_capid_t owner_cap,
        int32_t x,
        int32_t y,
        uint32_t w,
        uint32_t h,
        const char* title
    );
    Result<void> destroy_surface(uint32_t handle, nova_pid_t caller_pid);
    Result<void> move_surface(uint32_t handle, nova_pid_t caller_pid, int32_t x, int32_t y);
    Result<void> resize_surface(uint32_t handle, nova_pid_t caller_pid, uint32_t w, uint32_t h, float scale);
    Result<void> snap_surface(uint32_t handle, nova_pid_t caller_pid, SnapMode mode);
    void resize_viewport(uint32_t new_w, uint32_t new_h);
    void apply_auto_tiling();
    uint32_t viewport_width() const { return viewport_w_; }
    uint32_t viewport_height() const { return viewport_h_; }
    Result<void> focus_surface(uint32_t handle);
    Result<void> set_visible(uint32_t handle, bool visible);

    uint32_t focused_handle() const { return focused_handle_; }
    const SurfaceSlot* get_slot_by_order(size_t order_idx) const;
    size_t active_count() const { return active_count_; }
    uint32_t hit_test(int32_t x, int32_t y) const;

private:
    SurfaceSlot* resolve_handle(uint32_t handle);
    static void copy_title(char dst[TITLE_MAX_LEN], const char* src);

    SurfaceSlot slots_[MAX_SURFACES];
    size_t      z_order_[MAX_SURFACES];
    size_t      active_count_   = 0;
    uint32_t    focused_handle_ = 0;
    uint32_t    viewport_w_     = SCREEN_WIDTH;
    uint32_t    viewport_h_     = SCREEN_HEIGHT;
};

class PanelSecure {
public:
    void init();
    void update_telemetry(nova_pid_t active_pid, bool vault_armed, bool sentinel_ok, uint32_t risk_score);
    void set_network_active(bool active);
    bool is_network_active() const { return net_active_; }
    void set_hw_telemetry(uint32_t used_mb, uint32_t total_mb, bool acpi_ac, bool has_bat, bool audio_on, bool wifi_hw, bool bt_hw);
    bool is_launcher_hit(int32_t x, int32_t y) const;
    bool is_snap_left_hit(int32_t x, int32_t y) const;
    bool is_snap_right_hit(int32_t x, int32_t y) const;
    bool is_snap_max_hit(int32_t x, int32_t y) const;
    bool is_tile_toggle_hit(int32_t x, int32_t y) const;
    bool is_bg_toggle_hit(int32_t x, int32_t y) const;
    bool is_net_toggle_hit(int32_t x, int32_t y, uint32_t viewport_w = SCREEN_WIDTH) const;
    Result<void> render(VulkanRenderer& renderer, const char* active_title) const;
    Result<void> render(VulkanRenderer& renderer, const char* active_title, bool auto_tiling, bool launcher_open, uint8_t wallpaper_id = 0U) const;

    nova_pid_t active_pid() const { return active_pid_; }
    uint32_t ram_total_mb() const { return ram_total_mb_; }
    uint32_t ram_used_mb() const { return ram_used_mb_; }
    bool is_trusted_zone(int32_t y) const { return y >= 0 && static_cast<uint32_t>(y) < PANEL_HEIGHT; }

private:
    nova_pid_t active_pid_   = 0;
    bool       vault_armed_  = true;
    bool       sentinel_ok_  = true;
    bool       net_active_   = false; /* On-Demand Network: restricted/dormant by default */
    uint32_t   risk_score_   = 0;
    uint32_t   ram_used_mb_  = 0;
    uint32_t   ram_total_mb_ = 512;
    bool       acpi_ac_      = true;
    bool       has_battery_  = false;
    bool       audio_on_     = true;
    bool       wifi_hw_      = false;
    bool       bt_hw_        = false;
};

constexpr uint32_t NET_IDLE_TIMEOUT_FRAMES = 300U;
using NetOpFn = long (*)(uint64_t op, uint64_t cap_handle);

class DesktopManager {
public:
    void init();
    void set_net_cap_handle(nova_capid_t h);
    void set_net_op_fn(NetOpFn fn);
    void tick_idle();
    Result<void> resize_viewport(uint32_t new_w, uint32_t new_h, float scale);
    void set_wallpaper(uint8_t id);
    uint8_t wallpaper_id() const { return wallpaper_id_; }
    size_t settings_tab() const { return settings_tab_; }
    Result<void> request_net_packet_op();
    Result<void> handle_input(const nova_input_event_t& ev);
    Result<void> render_frame();

    Compositor&     compositor() { return compositor_; }
    VulkanRenderer& renderer()   { return renderer_; }
    PanelSecure&    panel()      { return panel_; }
    uint32_t        net_idle_frames() const { return net_idle_frames_; }
    bool            is_auto_tiling() const { return auto_tiling_; }
    bool            is_launcher_open() const { return launcher_open_; }
    size_t          vfs_selected() const { return vfs_selected_; }

private:
    Compositor     compositor_;
    VulkanRenderer renderer_;
    PanelSecure    panel_;
    NetOpFn        net_op_fn_      = nullptr;
    nova_capid_t   net_cap_handle_ = 0;
    uint32_t       net_idle_frames_= 0;
    bool           auto_tiling_    = false;
    bool           launcher_open_  = false;
    bool           scene_dirty_    = true;
    uint8_t        wallpaper_id_   = 0U;
    size_t         settings_tab_   = 0U;
    size_t         vfs_selected_   = 1U;
    uint32_t       term_handle_    = 0;
    uint32_t       vfs_handle_     = 0;
    uint32_t       sentinel_handle_= 0;
    uint32_t       about_handle_   = 0;
    uint32_t       stat_handle_    = 0;
    uint32_t       drag_handle_    = 0;
    uint32_t       resize_handle_  = 0;
    int32_t        drag_off_x_     = 0;
    int32_t        drag_off_y_     = 0;
    int32_t        resize_start_x_ = 0;
    int32_t        resize_start_y_ = 0;
    uint32_t       resize_orig_w_  = 0;
    uint32_t       resize_orig_h_  = 0;
    int32_t        cursor_x_       = static_cast<int32_t>(SCREEN_WIDTH / 2U);
    int32_t        cursor_y_       = static_cast<int32_t>(SCREEN_HEIGHT / 2U);
};

} // namespace nova::gui

#endif
