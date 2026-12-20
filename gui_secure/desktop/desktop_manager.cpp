#include "../include/gui_secure.hpp"

extern "C" {

uintptr_t __stack_chk_guard = 0x4E4F564147554931ULL;

__attribute__((noreturn))
void __stack_chk_fail(void) {
    nova_exit(1);
    for (;;) {}
}

} // extern "C"

namespace nova::gui {

static uint32_t capability_accent_for_pid(nova_pid_t pid, bool net_active) {
    if (pid == 100) return 0xFF38BDF8U;
    if (pid == 201) return 0xFF38BDF8U;
    if (pid == 205) return 0xFFF97316U;
    if (pid == 300) return 0xFF2ECC71U;
    if (pid == 204) return net_active ? 0xFF38BDF8U : 0xFFF59E0BU;
    return 0xFF38BDF8U;
}

static long default_net_syscall(uint64_t op, uint64_t cap_handle) {
#ifdef NOVA_HOST_TEST
    (void)op;
    (void)cap_handle;
    return -1L;
#else
    return nova_syscall3(SYS_NET_PACKET_OP, op, cap_handle, 0);
#endif
}

void DesktopManager::init() {
    compositor_.init();
    renderer_.reset();
    panel_.init();
    net_op_fn_ = default_net_syscall;
    net_cap_handle_ = 0U;
    net_idle_frames_ = 0U;
    auto_tiling_ = false;
    launcher_open_ = false;
    scene_dirty_ = true;
    wallpaper_id_ = 0U;
    settings_tab_ = 0U;
    vfs_selected_ = 1U;

    auto r0 = compositor_.create_surface(100, 4, 190, 96, 404, 224, "ADVANCED SETTINGS // 100");
    if (r0.ok()) {
        about_handle_ = r0.value;
        (void)compositor_.set_visible(about_handle_, false);
    }

    auto rf = compositor_.create_surface(205, 6, 198, 54, 404, 238, "FIREFOX LITE // 205");
    if (rf.ok()) {
        (void)compositor_.set_visible(rf.value, false);
    }

    auto r3 = compositor_.create_surface(204, 3, 404, 284, 380, 238, "NET POLICY // 204");
    if (r3.ok()) stat_handle_ = r3.value;

    auto r4 = compositor_.create_surface(300, 5, 404, 36, 380, 238, "SENTINEL & CAPS // 300");
    if (r4.ok()) sentinel_handle_ = r4.value;

    auto r2 = compositor_.create_surface(201, 2, 16, 284, 380, 238, "VFS EXPLORER // 201");
    if (r2.ok()) vfs_handle_ = r2.value;

    auto r1 = compositor_.create_surface(203, 1, 16, 36, 380, 238, "NOVA SHELL // 203");
    if (r1.ok()) term_handle_ = r1.value;

    (void)compositor_.focus_surface(term_handle_);
}

void DesktopManager::set_net_cap_handle(nova_capid_t h) {
    net_cap_handle_ = h;
}

void DesktopManager::set_net_op_fn(NetOpFn fn) {
    net_op_fn_ = (fn != nullptr) ? fn : default_net_syscall;
}

void DesktopManager::set_wallpaper(uint8_t id) {
    wallpaper_id_ = static_cast<uint8_t>(id & 3U);
    scene_dirty_ = true;
}

Result<void> DesktopManager::resize_viewport(uint32_t new_w, uint32_t new_h, float scale) {
    auto rv = renderer_.resize_viewport(new_w, new_h, scale);
    if (rv.failed()) return rv;
    uint32_t vw = renderer_.viewport_width();
    uint32_t vh = renderer_.viewport_height();
    compositor_.resize_viewport(vw, vh);
    if (auto_tiling_) {
        compositor_.apply_auto_tiling();
    }
    cursor_x_ = clamp_i32(cursor_x_, 0, static_cast<int32_t>(vw - 1U));
    cursor_y_ = clamp_i32(cursor_y_, 0, static_cast<int32_t>(vh - 1U));
    scene_dirty_ = true;
    return Result<void>::success();
}

void DesktopManager::tick_idle() {
    if (!panel_.is_network_active()) {
        net_idle_frames_ = 0U;
        return;
    }
    net_idle_frames_++;
    if (net_idle_frames_ >= NET_IDLE_TIMEOUT_FRAMES || net_op_fn_(NOVA_NET_OP_QUERY, net_cap_handle_) == 0L) {
        (void)net_op_fn_(NOVA_NET_OP_DISABLE, net_cap_handle_);
        panel_.set_network_active(false);
        net_idle_frames_ = 0U;
        scene_dirty_ = true;
    }
}

Result<void> DesktopManager::request_net_packet_op() {
    if (!panel_.is_network_active()) {
        return Result<void>::fail(Error::NoPermission);
    }
    long rc = net_op_fn_(NOVA_NET_OP_PACKET, net_cap_handle_);
    if (rc == 0L) {
        net_idle_frames_ = 0U;
        return Result<void>::success();
    }
    if (net_op_fn_(NOVA_NET_OP_QUERY, net_cap_handle_) == 0L) {
        panel_.set_network_active(false);
        scene_dirty_ = true;
    }
    return Result<void>::fail(Error::NoPermission);
}

Result<void> DesktopManager::handle_input(const nova_input_event_t& ev) {
    uint32_t vw = renderer_.viewport_width();
    uint32_t vh = renderer_.viewport_height();
    int32_t prev_x = cursor_x_;
    int32_t prev_y = cursor_y_;
    cursor_x_ = clamp_i32(ev.mouse_x, 0, static_cast<int32_t>(vw - 1U));
    cursor_y_ = clamp_i32(ev.mouse_y, 0, static_cast<int32_t>(vh - 1U));

    if (ev.type == NOVA_EVENT_KEY_DOWN) {
        scene_dirty_ = true;
        bool alt = (ev.modifiers & 4U) != 0U;
        if (alt && ev.keycode == 0x39U) {
            launcher_open_ = !launcher_open_;
            return Result<void>::success();
        }
        if (alt && ev.keycode == 0x14U) {
            auto_tiling_ = !auto_tiling_;
            if (auto_tiling_) compositor_.apply_auto_tiling();
            return Result<void>::success();
        }
        if (alt && ev.keycode == 0x11U) {
            set_wallpaper(static_cast<uint8_t>((wallpaper_id_ + 1U) & 3U));
            return Result<void>::success();
        }
        if (alt && ev.keycode == 0x1FU) {
            (void)compositor_.set_visible(about_handle_, true);
            (void)compositor_.focus_surface(about_handle_);
            return Result<void>::success();
        }
        if (alt && ev.keycode == 0x02U) {
            return compositor_.snap_surface(compositor_.focused_handle(), 1, SnapMode::LeftHalf);
        }
        if (alt && ev.keycode == 0x03U) {
            return compositor_.snap_surface(compositor_.focused_handle(), 1, SnapMode::RightHalf);
        }
        if (alt && ev.keycode == 0x04U) {
            return compositor_.snap_surface(compositor_.focused_handle(), 1, SnapMode::Maximize);
        }
        return Result<void>::success();
    }

    if (ev.type == NOVA_EVENT_MOUSE_DOWN) {
        scene_dirty_ = true;
        if (panel_.is_launcher_hit(cursor_x_, cursor_y_)) {
            launcher_open_ = !launcher_open_;
            return Result<void>::success();
        }
        if (panel_.is_snap_left_hit(cursor_x_, cursor_y_)) {
            return compositor_.snap_surface(compositor_.focused_handle(), 1, SnapMode::LeftHalf);
        }
        if (panel_.is_snap_right_hit(cursor_x_, cursor_y_)) {
            return compositor_.snap_surface(compositor_.focused_handle(), 1, SnapMode::RightHalf);
        }
        if (panel_.is_snap_max_hit(cursor_x_, cursor_y_)) {
            return compositor_.snap_surface(compositor_.focused_handle(), 1, SnapMode::Maximize);
        }
        if (panel_.is_tile_toggle_hit(cursor_x_, cursor_y_)) {
            auto_tiling_ = !auto_tiling_;
            if (auto_tiling_) compositor_.apply_auto_tiling();
            return Result<void>::success();
        }
        if (panel_.is_bg_toggle_hit(cursor_x_, cursor_y_)) {
            set_wallpaper(static_cast<uint8_t>((wallpaper_id_ + 1U) & 3U));
            return Result<void>::success();
        }
        if (panel_.is_net_toggle_hit(cursor_x_, cursor_y_, vw)) {
            bool next = !panel_.is_network_active();
            long rc = net_op_fn_(next ? NOVA_NET_OP_ENABLE : NOVA_NET_OP_DISABLE, net_cap_handle_);
            if (rc == 0L) {
                panel_.set_network_active(next);
                net_idle_frames_ = 0U;
                return Result<void>::success();
            }
            panel_.set_network_active(false);
            net_idle_frames_ = 0U;
            return Result<void>::fail(Error::NoPermission);
        }
        if (panel_.is_trusted_zone(cursor_y_)) {
            return Result<void>::success();
        }

        if (launcher_open_) {
            if (cursor_x_ >= 10 && cursor_x_ < 302 && cursor_y_ >= 30 && cursor_y_ < 276) {
                if (cursor_x_ >= 20 && cursor_x_ < 292 && cursor_y_ >= 82 && cursor_y_ < 222) {
                    size_t row = static_cast<size_t>((cursor_y_ - 82) / 28);
                    uint32_t targets[5] = {term_handle_, vfs_handle_, sentinel_handle_, stat_handle_, about_handle_};
                    if (row < 5U && targets[row] != 0U) {
                        (void)compositor_.set_visible(targets[row], true);
                        (void)compositor_.focus_surface(targets[row]);
                        if (auto_tiling_) compositor_.apply_auto_tiling();
                        launcher_open_ = false;
                    }
                }
                return Result<void>::success();
            }
            launcher_open_ = false;
        }

        uint32_t hit = compositor_.hit_test(cursor_x_, cursor_y_);
        if (hit != 0U) {
            auto f = compositor_.focus_surface(hit);
            if (f.failed()) return f;
            for (size_t i = 0; i < compositor_.active_count(); ++i) {
                const SurfaceSlot* s = compositor_.get_slot_by_order(i);
                if (s != nullptr && s->desc.surface_id == hit) {
                    panel_.update_telemetry(s->owner_pid, true, true, 0U);
                    int32_t rel_x = cursor_x_ - s->desc.x;
                    int32_t rel_y = cursor_y_ - s->desc.y;
                    if (s->owner_pid == 201 && rel_y >= 50 && rel_y < 130) {
                        size_t r = static_cast<size_t>((rel_y - 50) / 20);
                        if (r < 4U) vfs_selected_ = r;
                        return Result<void>::success();
                    }
                    if (s->owner_pid == 100) {
                        if (rel_y >= 30 && rel_y < 52 && rel_x >= 12) {
                            size_t tab = static_cast<size_t>((rel_x - 12) / 86);
                            if (tab < 4U) {
                                settings_tab_ = tab;
                                return Result<void>::success();
                            }
                        }
                        if (settings_tab_ == 3U && rel_y >= 74 && rel_y < 100 && rel_x >= 14) {
                            uint8_t wid = static_cast<uint8_t>((rel_x - 14) / 86);
                            if (wid < 4U) {
                                set_wallpaper(wid);
                                return Result<void>::success();
                            }
                        }
                    }
                    int32_t rx2 = s->desc.x + static_cast<int32_t>(s->desc.width);
                    int32_t ry2 = s->desc.y + static_cast<int32_t>(s->desc.height);
                    if (cursor_x_ >= rx2 - 14 && cursor_y_ >= ry2 - 14) {
                        resize_handle_ = hit;
                        resize_start_x_ = cursor_x_;
                        resize_start_y_ = cursor_y_;
                        resize_orig_w_ = s->desc.width;
                        resize_orig_h_ = s->desc.height;
                    } else if (cursor_y_ <= s->desc.y + 24) {
                        drag_handle_ = hit;
                        drag_off_x_ = cursor_x_ - s->desc.x;
                        drag_off_y_ = cursor_y_ - s->desc.y;
                    }
                    break;
                }
            }
        }
    } else if (ev.type == NOVA_EVENT_MOUSE_MOVE) {
        if (resize_handle_ != 0U) {
            scene_dirty_ = true;
            for (size_t i = 0; i < compositor_.active_count(); ++i) {
                const SurfaceSlot* s = compositor_.get_slot_by_order(i);
                if (s != nullptr && s->desc.surface_id == resize_handle_) {
                    int32_t dw = cursor_x_ - resize_start_x_;
                    int32_t dh = cursor_y_ - resize_start_y_;
                    int32_t cand_w = static_cast<int32_t>(resize_orig_w_) + dw;
                    int32_t cand_h = static_cast<int32_t>(resize_orig_h_) + dh;
                    uint32_t safe_w = static_cast<uint32_t>(clamp_i32(cand_w, static_cast<int32_t>(MIN_WIN_W), static_cast<int32_t>(vw)));
                    uint32_t safe_h = static_cast<uint32_t>(clamp_i32(cand_h, static_cast<int32_t>(MIN_WIN_H), static_cast<int32_t>(vh - PANEL_HEIGHT)));
                    return compositor_.resize_surface(resize_handle_, s->owner_pid, safe_w, safe_h, 1.0f);
                }
            }
        } else if (drag_handle_ != 0U) {
            scene_dirty_ = true;
            for (size_t i = 0; i < compositor_.active_count(); ++i) {
                const SurfaceSlot* s = compositor_.get_slot_by_order(i);
                if (s != nullptr && s->desc.surface_id == drag_handle_) {
                    return compositor_.move_surface(
                        drag_handle_,
                        s->owner_pid,
                        cursor_x_ - drag_off_x_,
                        cursor_y_ - drag_off_y_
                    );
                }
            }
        } else if (!scene_dirty_ && (cursor_x_ != prev_x || cursor_y_ != prev_y)) {
            return renderer_.render_cursor_only(prev_x, prev_y, cursor_x_, cursor_y_, 0xFF00E5FFU);
        }
    } else if (ev.type == NOVA_EVENT_MOUSE_UP) {
        if (drag_handle_ != 0U) {
            if (cursor_x_ <= 12) {
                (void)compositor_.snap_surface(drag_handle_, 1, SnapMode::LeftHalf);
            } else if (cursor_x_ >= static_cast<int32_t>(vw - 12U)) {
                (void)compositor_.snap_surface(drag_handle_, 1, SnapMode::RightHalf);
            } else if (cursor_y_ <= static_cast<int32_t>(PANEL_HEIGHT + 6U)) {
                (void)compositor_.snap_surface(drag_handle_, 1, SnapMode::Maximize);
            }
            scene_dirty_ = true;
        }
        drag_handle_ = 0U;
        resize_handle_ = 0U;
    }

    return Result<void>::success();
}

Result<void> DesktopManager::render_frame() {
    uint32_t vw = renderer_.viewport_width();
    uint32_t vh = renderer_.viewport_height();

    uint32_t wp_bg[4] = {0xFF070B1AU, 0xFF061024U, 0xFF041210U, 0xFF0C0E26U};
    uint32_t wp_grid[4] = {0xFF111E38U, 0xFF122A4AU, 0xFF103024U, 0xFF1E2C4CU};
    uint32_t wi = wallpaper_id_ & 3U;

    auto r0 = renderer_.begin_render_pass(wp_bg[wi]);
    if (r0.failed()) return r0;

    (void)renderer_.push_grid((wi == 2U) ? 32U : 48U, wp_grid[wi]);
    (void)renderer_.push_hud_brackets(4, static_cast<int32_t>(PANEL_HEIGHT + 3U), vw - 8U, vh - PANEL_HEIGHT - 6U, 12U, 0xFF264673U);

    const char* focused_title = "NOVA HUD";
    for (size_t i = 0; i < compositor_.active_count(); ++i) {
        const SurfaceSlot* s = compositor_.get_slot_by_order(i);
        if (s == nullptr || (s->desc.flags & 0x04U) == 0U) continue;
        bool focused = (s->desc.surface_id == compositor_.focused_handle());
        if (focused) focused_title = s->title;

        uint32_t accent = capability_accent_for_pid(s->owner_pid, panel_.is_network_active());
        uint32_t border = focused ? accent : 0xFF28344DU;

        auto rw = renderer_.push_fill_rect(s->desc.x, s->desc.y, s->desc.width, s->desc.height, 0xFF0F1524U);
        if (rw.failed()) return rw;
        auto rt = renderer_.push_fill_rect(s->desc.x, s->desc.y, s->desc.width, 24U, focused ? 0xFF162038U : 0xFF121829U);
        if (rt.failed()) return rt;
        auto rb = renderer_.push_draw_rect(s->desc.x, s->desc.y, s->desc.width, s->desc.height, border);
        if (rb.failed()) return rb;

        if (focused) {
            (void)renderer_.push_hud_brackets(s->desc.x - 2, s->desc.y - 2, s->desc.width + 4U, s->desc.height + 4U, 10U, accent);
        }

        (void)renderer_.push_diamond(s->desc.x + 14, s->desc.y + 12, 4U, accent);
        (void)renderer_.push_label(s->desc.x + 26, s->desc.y + 8, s->title, 0xFFE2E8F0U);
        if (s->owner_pid == 201) {
            (void)renderer_.push_label(s->desc.x + 12, s->desc.y + 34, "RAMFS / [CAP:VFS_READ]", 0xFF00E5FFU);
            (void)renderer_.push_fill_rect(s->desc.x + 10, s->desc.y + 50 + static_cast<int32_t>(vfs_selected_ * 20U), s->desc.width - 20U, 18U, 0xFF102E44U);
        } else if (s->owner_pid == 300) {
            (void)renderer_.push_label(s->desc.x + 12, s->desc.y + 34, "WHITELIST PIDS ACTIVE", 0xFF2ECC71U);
            (void)renderer_.push_label(s->desc.x + 12, s->desc.y + 54, panel_.is_network_active() ? "NET CAP:ACTIVE" : "NET CAP:DORMANT", accent);
        } else if (s->owner_pid == 100) {
            (void)renderer_.push_fill_rect(s->desc.x + 12 + static_cast<int32_t>(settings_tab_ * 86U), s->desc.y + 30, 80U, 20U, 0xFF0E344AU);
            (void)renderer_.push_label(s->desc.x + 16, s->desc.y + 36, "NET SEC SYS UI", 0xFF00E5FFU);
        }
        (void)renderer_.push_fill_rect(
            s->desc.x + static_cast<int32_t>(s->desc.width) - 10,
            s->desc.y + static_cast<int32_t>(s->desc.height) - 10,
            8U,
            8U,
            accent
        );
    }

    int32_t dock_x = static_cast<int32_t>((vw - 420U) / 2U);
    int32_t dock_y = static_cast<int32_t>(vh - DOCK_HEIGHT - 10U);
    (void)renderer_.push_fill_rect(dock_x, dock_y, 420U, DOCK_HEIGHT, 0xFF0C1220U);
    (void)renderer_.push_draw_rect(dock_x, dock_y, 420U, DOCK_HEIGHT, 0xFF1E3A5FU);
    (void)renderer_.push_hud_brackets(dock_x - 2, dock_y - 2, 424U, DOCK_HEIGHT + 4U, 8U, 0xFF00E5FFU);

    if (launcher_open_) {
        (void)renderer_.push_fill_rect(10, 30, 292U, 246U, 0xFF0C1220U);
        (void)renderer_.push_draw_rect(10, 30, 292U, 246U, 0xFF00E5FFU);
        (void)renderer_.push_label(20, 38, "NOVA HYBRID LAUNCHER", 0xFF00E5FFU);
    }

    auto rp = panel_.render(renderer_, focused_title, auto_tiling_, launcher_open_, wallpaper_id_);
    if (rp.failed()) return rp;

    auto res = renderer_.submit_and_present();
    if (res.failed()) return res;
    renderer_.commit_scene();
    scene_dirty_ = false;
    (void)renderer_.render_cursor_only(cursor_x_, cursor_y_, cursor_x_, cursor_y_, 0xFF00E5FFU);
    return Result<void>::success();
}

} // namespace nova::gui

#ifndef NOVA_HOST_TEST
static void print_serial(const char* s) {
    while (*s != '\0') {
        nova_print(*s++);
    }
}

static inline long recv_gui_msg(long* out_tag, long* out_d0, long* out_d1, long* out_badge) {
    register long r10 __asm__("r10") = 0;
    register long r8  __asm__("r8")  = 0;
    long status = SYS_RECV_MSG;
    long tag = 0;
    long d1 = 0;
    __asm__ volatile(
        "push %%rbx\n\t"
        "xor %%rbx, %%rbx\n\t"
        "syscall\n\t"
        "mov %%rbx, %[tag]\n\t"
        "pop %%rbx"
        : "+a"(status), [tag] "=&r"(tag), "+r"(r10), "=d"(d1), "+r"(r8)
        :
        : "memory", "rcx", "r11"
    );
    *out_tag = tag;
    *out_d0 = r10;
    *out_d1 = d1;
    *out_badge = r8;
    return status;
}

static nova::gui::DesktopManager g_desktop;

extern "C" __attribute__((noreturn))
void _start(void) {
    g_desktop.init();

    volatile float nan_val = 0.0f / 0.0f;
    auto res_nan = g_desktop.compositor().resize_surface(
        g_desktop.compositor().focused_handle(),
        203,
        380U,
        238U,
        nan_val
    );
    auto res_render = g_desktop.render_frame();
    if (res_nan.ok() && res_render.ok()) {
        print_serial("[GUI_CPP] Hybrid UI v2 + Responsive Viewport + Wallpaper + Settings ready.\n");
    }

    for (;;) {
        long tag = 0, d0 = 0, d1 = 0, badge = 0;
        long st = recv_gui_msg(&tag, &d0, &d1, &badge);
        (void)badge;
        if (st != 0) {
            g_desktop.tick_idle();
            nova_yield();
            continue;
        }
        if (tag == 0x0999L) {
            print_serial("[GUI_CPP] Shutting down cleanly.\n");
            nova_exit(0);
        }
        if (tag == 0x0307L || tag == 0x0308L || tag == 0x030FL) {
            bool active = (tag == 0x0307L) && (nova_syscall3(SYS_NET_PACKET_OP, NOVA_NET_OP_QUERY, 0, 0) == 1L);
            g_desktop.panel().set_network_active(active);
        }
        nova_input_event_t ev{};
        ev.type = static_cast<uint32_t>(d0 & 0xFFFFFFFFL);
        ev.mouse_x = static_cast<int32_t>(d1 & 0xFFFFL);
        ev.mouse_y = static_cast<int32_t>((d1 >> 16) & 0xFFFFL);
        (void)g_desktop.handle_input(ev);
        g_desktop.tick_idle();
        if (ev.type != NOVA_EVENT_MOUSE_MOVE) {
            (void)g_desktop.render_frame();
        }
        (void)nova_syscall5(SYS_SEND_MSG, 0, 0x0502L, g_desktop.renderer().frame_counter(), 0, 0);
    }
}
#endif
