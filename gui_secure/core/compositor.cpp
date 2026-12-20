#include "../include/gui_secure.hpp"

namespace nova::gui {

void Compositor::copy_title(char dst[TITLE_MAX_LEN], const char* src) {
    size_t i = 0;
    if (src != nullptr) {
        for (; i + 1 < TITLE_MAX_LEN && src[i] != '\0'; ++i) {
            dst[i] = src[i];
        }
    }
    dst[i] = '\0';
}

void Compositor::init() {
    active_count_ = 0;
    focused_handle_ = 0;
    viewport_w_ = SCREEN_WIDTH;
    viewport_h_ = SCREEN_HEIGHT;
    for (size_t i = 0; i < MAX_SURFACES; ++i) {
        slots_[i].in_use = false;
        slots_[i].generation = 1U;
        slots_[i].owner_pid = 0;
        slots_[i].owner_cap = 0;
        slots_[i].desc = {0U, 0, 0, 0U, 0U, 0U};
        slots_[i].title[0] = '\0';
        z_order_[i] = i;
    }
}

SurfaceSlot* Compositor::resolve_handle(uint32_t handle) {
    if (handle == 0U) return nullptr;
    uint32_t idx = (handle & 0xFFFFU) - 1U;
    uint32_t gen = (handle >> 16U) & 0xFFFFU;
    if (idx >= MAX_SURFACES) return nullptr;
    SurfaceSlot& s = slots_[idx];
    if (!s.in_use || s.generation != gen) return nullptr;
    return &s;
}

Result<uint32_t> Compositor::create_surface(
    nova_pid_t owner_pid,
    nova_capid_t owner_cap,
    int32_t x,
    int32_t y,
    uint32_t w,
    uint32_t h,
    const char* title
) {
    if (owner_pid == 0 || owner_cap == 0) {
        return Result<uint32_t>::fail(Error::NoPermission);
    }
    if (active_count_ >= MAX_SURFACES) {
        return Result<uint32_t>::fail(Error::NoMemory);
    }

    for (size_t i = 0; i < MAX_SURFACES; ++i) {
        if (!slots_[i].in_use) {
            uint32_t safe_w = clamp_u32(w, MIN_WIN_W, SCREEN_WIDTH);
            uint32_t safe_h = clamp_u32(h, MIN_WIN_H, SCREEN_HEIGHT - PANEL_HEIGHT);
            int32_t max_x = static_cast<int32_t>(SCREEN_WIDTH - safe_w);
            int32_t max_y = static_cast<int32_t>(SCREEN_HEIGHT - safe_h);
            int32_t safe_x = clamp_i32(x, 0, max_x);
            int32_t safe_y = clamp_i32(y, static_cast<int32_t>(PANEL_HEIGHT), max_y);

            uint32_t gen = slots_[i].generation;
            uint32_t handle = ((gen & 0xFFFFU) << 16U) | static_cast<uint32_t>(i + 1U);

            slots_[i].in_use = true;
            slots_[i].owner_pid = owner_pid;
            slots_[i].owner_cap = owner_cap;
            slots_[i].desc = {handle, safe_x, safe_y, safe_w, safe_h, 0x0DU};
            copy_title(slots_[i].title, title);

            z_order_[active_count_] = i;
            active_count_++;
            focused_handle_ = handle;
            return Result<uint32_t>::success(handle);
        }
    }
    return Result<uint32_t>::fail(Error::NoMemory);
}

Result<void> Compositor::destroy_surface(uint32_t handle, nova_pid_t caller_pid) {
    SurfaceSlot* s = resolve_handle(handle);
    if (s == nullptr) {
        return Result<void>::fail(Error::NotFound);
    }
    if (caller_pid != 1 && s->owner_pid != caller_pid) {
        return Result<void>::fail(Error::NoPermission);
    }

    size_t slot_idx = static_cast<size_t>((handle & 0xFFFFU) - 1U);
    s->in_use = false;
    s->generation = (s->generation + 1U) & 0xFFFFU;
    if (s->generation == 0U) s->generation = 1U;
    s->owner_pid = 0;
    s->owner_cap = 0;

    bool found = false;
    for (size_t i = 0; i < active_count_; ++i) {
        if (z_order_[i] == slot_idx) found = true;
        if (found && i + 1 < active_count_) {
            z_order_[i] = z_order_[i + 1];
        }
    }
    if (found && active_count_ > 0) {
        active_count_--;
    }

    if (focused_handle_ == handle) {
        focused_handle_ = (active_count_ > 0)
            ? slots_[z_order_[active_count_ - 1]].desc.surface_id
            : 0U;
    }
    return Result<void>::success();
}

Result<void> Compositor::move_surface(uint32_t handle, nova_pid_t caller_pid, int32_t x, int32_t y) {
    SurfaceSlot* s = resolve_handle(handle);
    if (s == nullptr) {
        return Result<void>::fail(Error::NotFound);
    }
    if (caller_pid != 1 && s->owner_pid != caller_pid) {
        return Result<void>::fail(Error::NoPermission);
    }

    int32_t max_x = static_cast<int32_t>(viewport_w_ - s->desc.width);
    int32_t max_y = static_cast<int32_t>(viewport_h_ - s->desc.height);
    s->desc.x = clamp_i32(x, 0, max_x);
    s->desc.y = clamp_i32(y, static_cast<int32_t>(PANEL_HEIGHT), max_y);
    return Result<void>::success();
}

Result<void> Compositor::resize_surface(
    uint32_t handle,
    nova_pid_t caller_pid,
    uint32_t w,
    uint32_t h,
    float scale
) {
    SurfaceSlot* s = resolve_handle(handle);
    if (s == nullptr) {
        return Result<void>::fail(Error::NotFound);
    }
    if (caller_pid != 1 && s->owner_pid != caller_pid) {
        return Result<void>::fail(Error::NoPermission);
    }

    uint32_t new_w = scale_dim_safe(w, scale, MIN_WIN_W, viewport_w_);
    uint32_t new_h = scale_dim_safe(h, scale, MIN_WIN_H, viewport_h_ - PANEL_HEIGHT);
    s->desc.width = new_w;
    s->desc.height = new_h;

    int32_t max_x = static_cast<int32_t>(viewport_w_ - new_w);
    int32_t max_y = static_cast<int32_t>(viewport_h_ - new_h);
    s->desc.x = clamp_i32(s->desc.x, 0, max_x);
    s->desc.y = clamp_i32(s->desc.y, static_cast<int32_t>(PANEL_HEIGHT), max_y);
    return Result<void>::success();
}

void Compositor::resize_viewport(uint32_t new_w, uint32_t new_h) {
    uint32_t old_w = (viewport_w_ == 0U) ? SCREEN_WIDTH : viewport_w_;
    uint32_t old_h = (viewport_h_ == 0U) ? SCREEN_HEIGHT : viewport_h_;
    viewport_w_ = clamp_u32(new_w, MIN_FB_WIDTH, MAX_FB_WIDTH);
    viewport_h_ = clamp_u32(new_h, MIN_FB_HEIGHT, MAX_FB_HEIGHT);
    uint32_t max_ws_h = viewport_h_ - PANEL_HEIGHT - DOCK_HEIGHT - 22U;

    for (size_t i = 0; i < active_count_; ++i) {
        SurfaceSlot& s = slots_[z_order_[i]];
        if (!s.in_use) continue;
        uint32_t nx = static_cast<uint32_t>((static_cast<uint64_t>(clamp_i32(s.desc.x, 0, static_cast<int32_t>(old_w))) * viewport_w_) / old_w);
        uint32_t ny = static_cast<uint32_t>((static_cast<uint64_t>(clamp_i32(s.desc.y, static_cast<int32_t>(PANEL_HEIGHT), static_cast<int32_t>(old_h))) * viewport_h_) / old_h);
        uint32_t sw = clamp_u32(static_cast<uint32_t>((static_cast<uint64_t>(s.desc.width) * viewport_w_) / old_w), MIN_WIN_W, viewport_w_ - 16U);
        uint32_t sh = clamp_u32(static_cast<uint32_t>((static_cast<uint64_t>(s.desc.height) * viewport_h_) / old_h), MIN_WIN_H, max_ws_h);
        s.desc.width = sw;
        s.desc.height = sh;
        s.desc.x = clamp_i32(static_cast<int32_t>(nx), 0, static_cast<int32_t>(viewport_w_ - sw));
        s.desc.y = clamp_i32(static_cast<int32_t>(ny), static_cast<int32_t>(PANEL_HEIGHT), static_cast<int32_t>(viewport_h_ - sh));
    }
}

Result<void> Compositor::snap_surface(uint32_t handle, nova_pid_t caller_pid, SnapMode mode) {
    SurfaceSlot* s = resolve_handle(handle);
    if (s == nullptr) {
        return Result<void>::fail(Error::NotFound);
    }
    if (caller_pid != 1 && s->owner_pid != caller_pid) {
        return Result<void>::fail(Error::NoPermission);
    }
    const int32_t ws_x = 8;
    const int32_t ws_y = static_cast<int32_t>(PANEL_HEIGHT + 4U);
    const uint32_t ws_w = viewport_w_ - 16U;
    const uint32_t ws_h = viewport_h_ - PANEL_HEIGHT - DOCK_HEIGHT - 22U;
    const uint32_t half_w = (ws_w - 8U) / 2U;

    s->desc.flags |= 0x04U;
    s->desc.y = ws_y;
    s->desc.height = ws_h;
    if (mode == SnapMode::LeftHalf) {
        s->desc.x = ws_x;
        s->desc.width = half_w;
    } else if (mode == SnapMode::RightHalf) {
        s->desc.x = ws_x + static_cast<int32_t>(half_w + 8U);
        s->desc.width = half_w;
    } else {
        s->desc.x = ws_x;
        s->desc.width = ws_w;
    }
    return Result<void>::success();
}

void Compositor::apply_auto_tiling() {
    size_t vis[MAX_SURFACES];
    size_t vis_cnt = 0;
    for (size_t rev = active_count_; rev > 0; --rev) {
        size_t slot_idx = z_order_[rev - 1];
        if (slots_[slot_idx].in_use && (slots_[slot_idx].desc.flags & 0x04U) != 0U) {
            vis[vis_cnt++] = slot_idx;
        }
    }
    if (vis_cnt == 0U) return;

    const int32_t ws_x = 8;
    const int32_t ws_y = static_cast<int32_t>(PANEL_HEIGHT + 4U);
    const uint32_t ws_w = viewport_w_ - 16U;
    const uint32_t ws_h = viewport_h_ - PANEL_HEIGHT - DOCK_HEIGHT - 22U;

    if (vis_cnt == 1U) {
        SurfaceSlot& m = slots_[vis[0]];
        m.desc.x = ws_x;
        m.desc.y = ws_y;
        m.desc.width = ws_w;
        m.desc.height = ws_h;
        return;
    }

    const uint32_t gap = 8U;
    const uint32_t left_w = (ws_w - gap) / 2U;
    const int32_t right_x = ws_x + static_cast<int32_t>(left_w + gap);
    const uint32_t right_w = ws_w - left_w - gap;

    slots_[vis[0]].desc.x = ws_x;
    slots_[vis[0]].desc.y = ws_y;
    slots_[vis[0]].desc.width = left_w;
    slots_[vis[0]].desc.height = ws_h;

    size_t stack_cnt = vis_cnt - 1U;
    uint32_t cell_h = (ws_h - gap * static_cast<uint32_t>(stack_cnt - 1U)) / static_cast<uint32_t>(stack_cnt);
    for (size_t i = 0; i < stack_cnt; ++i) {
        int32_t cy = ws_y + static_cast<int32_t>(i * (cell_h + gap));
        uint32_t ch = (i + 1U == stack_cnt)
            ? static_cast<uint32_t>((ws_y + static_cast<int32_t>(ws_h)) - cy)
            : cell_h;
        SurfaceSlot& s = slots_[vis[i + 1U]];
        s.desc.x = right_x;
        s.desc.y = cy;
        s.desc.width = right_w;
        s.desc.height = (ch < MIN_WIN_H) ? MIN_WIN_H : ch;
    }
}

Result<void> Compositor::focus_surface(uint32_t handle) {
    SurfaceSlot* s = resolve_handle(handle);
    if (s == nullptr) {
        return Result<void>::fail(Error::NotFound);
    }

    size_t slot_idx = static_cast<size_t>((handle & 0xFFFFU) - 1U);
    size_t pos = active_count_;
    for (size_t i = 0; i < active_count_; ++i) {
        if (z_order_[i] == slot_idx) {
            pos = i;
            break;
        }
    }
    if (pos < active_count_) {
        for (size_t i = pos; i + 1 < active_count_; ++i) {
            z_order_[i] = z_order_[i + 1];
        }
        z_order_[active_count_ - 1] = slot_idx;
    }
    focused_handle_ = handle;
    return Result<void>::success();
}

Result<void> Compositor::set_visible(uint32_t handle, bool visible) {
    SurfaceSlot* s = resolve_handle(handle);
    if (s == nullptr) {
        return Result<void>::fail(Error::NotFound);
    }
    if (visible) {
        s->desc.flags |= 0x04U;
    } else {
        s->desc.flags &= ~0x04U;
    }
    return Result<void>::success();
}

const SurfaceSlot* Compositor::get_slot_by_order(size_t order_idx) const {
    if (order_idx >= active_count_) return nullptr;
    const SurfaceSlot& s = slots_[z_order_[order_idx]];
    return s.in_use ? &s : nullptr;
}

uint32_t Compositor::hit_test(int32_t x, int32_t y) const {
    if (y < static_cast<int32_t>(PANEL_HEIGHT)) return 0U;
    for (size_t rev = active_count_; rev > 0; --rev) {
        const SurfaceSlot& s = slots_[z_order_[rev - 1]];
        if (!s.in_use || (s.desc.flags & 0x04U) == 0U) continue;
        int32_t x2 = s.desc.x + static_cast<int32_t>(s.desc.width);
        int32_t y2 = s.desc.y + static_cast<int32_t>(s.desc.height);
        if (x >= s.desc.x && x < x2 && y >= s.desc.y && y < y2) {
            return s.desc.surface_id;
        }
    }
    return 0U;
}

} // namespace nova::gui
