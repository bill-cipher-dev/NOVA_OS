#include "../include/gui_secure.hpp"

namespace nova::gui {

void VulkanRenderer::reset() {
    cmd_count_ = 0;
    viewport_w_ = SCREEN_WIDTH;
    viewport_h_ = SCREEN_HEIGHT;
    pass_open_ = false;
    scene_committed_ = false;
    last_dirty_ = {0, 0, 0U, 0U, false};
}

Result<void> VulkanRenderer::resize_viewport(uint32_t new_w, uint32_t new_h, float scale) {
    uint32_t target_w = scale_dim_safe(new_w, scale, MIN_FB_WIDTH, MAX_FB_WIDTH);
    uint32_t target_h = scale_dim_safe(new_h, scale, MIN_FB_HEIGHT, MAX_FB_HEIGHT);
    viewport_w_ = target_w;
    viewport_h_ = target_h;
    scene_committed_ = false;
    last_dirty_ = {0, 0, viewport_w_, viewport_h_, true};
    return Result<void>::success();
}

void VulkanRenderer::mark_dirty(int32_t x, int32_t y, uint32_t w, uint32_t h) {
    if (w == 0U || h == 0U) return;
    int32_t x0 = clamp_i32(x, 0, static_cast<int32_t>(viewport_w_));
    int32_t y0 = clamp_i32(y, 0, static_cast<int32_t>(viewport_h_));
    int64_t rx1 = static_cast<int64_t>(x) + static_cast<int64_t>(w);
    int64_t ry1 = static_cast<int64_t>(y) + static_cast<int64_t>(h);
    int32_t x1 = (rx1 > static_cast<int64_t>(viewport_w_)) ? static_cast<int32_t>(viewport_w_) : static_cast<int32_t>(rx1);
    int32_t y1 = (ry1 > static_cast<int64_t>(viewport_h_)) ? static_cast<int32_t>(viewport_h_) : static_cast<int32_t>(ry1);
    if (x1 <= x0 || y1 <= y0) return;

    if (!last_dirty_.valid) {
        last_dirty_ = {x0, y0, static_cast<uint32_t>(x1 - x0), static_cast<uint32_t>(y1 - y0), true};
        return;
    }
    int32_t cur_x1 = last_dirty_.x + static_cast<int32_t>(last_dirty_.w);
    int32_t cur_y1 = last_dirty_.y + static_cast<int32_t>(last_dirty_.h);
    int32_t ux0 = (x0 < last_dirty_.x) ? x0 : last_dirty_.x;
    int32_t uy0 = (y0 < last_dirty_.y) ? y0 : last_dirty_.y;
    int32_t ux1 = (x1 > cur_x1) ? x1 : cur_x1;
    int32_t uy1 = (y1 > cur_y1) ? y1 : cur_y1;
    last_dirty_ = {ux0, uy0, static_cast<uint32_t>(ux1 - ux0), static_cast<uint32_t>(uy1 - uy0), true};
}

void VulkanRenderer::commit_scene() {
    size_t len = static_cast<size_t>(viewport_w_) * static_cast<size_t>(viewport_h_);
    for (size_t i = 0; i < len; ++i) {
        scene_buffer_[i] = backbuffer_[i];
    }
    scene_committed_ = true;
}

void VulkanRenderer::restore_rect_from_scene(int32_t x, int32_t y, uint32_t w, uint32_t h) {
    if (!scene_committed_ || w == 0U || h == 0U) return;
    int32_t x0 = clamp_i32(x, 0, static_cast<int32_t>(viewport_w_));
    int32_t y0 = clamp_i32(y, 0, static_cast<int32_t>(viewport_h_));
    int64_t rx1 = static_cast<int64_t>(x) + static_cast<int64_t>(w);
    int64_t ry1 = static_cast<int64_t>(y) + static_cast<int64_t>(h);
    int32_t x1 = (rx1 > static_cast<int64_t>(viewport_w_)) ? static_cast<int32_t>(viewport_w_) : static_cast<int32_t>(rx1);
    int32_t y1 = (ry1 > static_cast<int64_t>(viewport_h_)) ? static_cast<int32_t>(viewport_h_) : static_cast<int32_t>(ry1);
    for (int32_t py = y0; py < y1; ++py) {
        uint32_t row = static_cast<uint32_t>(py) * viewport_w_;
        for (int32_t px = x0; px < x1; ++px) {
            uint32_t idx = row + static_cast<uint32_t>(px);
            backbuffer_[idx] = scene_buffer_[idx];
        }
    }
}

Result<void> VulkanRenderer::render_cursor_only(
    int32_t old_x,
    int32_t old_y,
    int32_t new_x,
    int32_t new_y,
    uint32_t cursor_color
) {
    if (!scene_committed_) return Result<void>::fail(Error::InvalidArg);
    last_dirty_ = {0, 0, 0U, 0U, false};
    restore_rect_from_scene(old_x - 5, old_y - 5, 11U, 11U);
    mark_dirty(old_x - 5, old_y - 5, 11U, 11U);
    exec_draw_diamond(new_x, new_y, 4U, cursor_color);
    mark_dirty(new_x - 5, new_y - 5, 11U, 11U);
    frame_id_++;
    return Result<void>::success();
}

Result<void> VulkanRenderer::begin_render_pass(uint32_t clear_color) {
    cmd_count_ = 0;
    pass_open_ = true;
    cmds_[cmd_count_] = {RenderCmdType::Clear, 0, 0, viewport_w_, viewport_h_, clear_color, {0}};
    cmd_count_++;
    return Result<void>::success();
}

Result<void> VulkanRenderer::push_grid(uint32_t step, uint32_t color) {
    if (!pass_open_) return Result<void>::fail(Error::InvalidArg);
    if (cmd_count_ >= MAX_DRAW_CMDS) return Result<void>::fail(Error::Overflow);
    uint32_t safe_step = clamp_u32(step, 16U, 256U);
    cmds_[cmd_count_++] = {RenderCmdType::DrawGrid, 0, 0, safe_step, safe_step, color, {0}};
    return Result<void>::success();
}

Result<void> VulkanRenderer::push_fill_rect(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t color) {
    if (!pass_open_) return Result<void>::fail(Error::InvalidArg);
    if (cmd_count_ >= MAX_DRAW_CMDS) return Result<void>::fail(Error::Overflow);
    cmds_[cmd_count_++] = {RenderCmdType::FillRect, x, y, w, h, color, {0}};
    return Result<void>::success();
}

Result<void> VulkanRenderer::push_draw_rect(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t color) {
    if (!pass_open_) return Result<void>::fail(Error::InvalidArg);
    if (cmd_count_ >= MAX_DRAW_CMDS) return Result<void>::fail(Error::Overflow);
    cmds_[cmd_count_++] = {RenderCmdType::DrawRect, x, y, w, h, color, {0}};
    return Result<void>::success();
}

Result<void> VulkanRenderer::push_hud_brackets(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t arm, uint32_t color) {
    if (!pass_open_) return Result<void>::fail(Error::InvalidArg);
    if (cmd_count_ >= MAX_DRAW_CMDS) return Result<void>::fail(Error::Overflow);
    uint32_t safe_arm = clamp_u32(arm, 4U, 24U);
    RenderCommand& c = cmds_[cmd_count_++];
    c.type = RenderCmdType::DrawHudBrackets;
    c.x = x;
    c.y = y;
    c.w = w;
    c.h = h;
    c.color = color;
    c.text[0] = static_cast<char>(safe_arm);
    c.text[1] = '\0';
    return Result<void>::success();
}

Result<void> VulkanRenderer::push_diamond(int32_t cx, int32_t cy, uint32_t radius, uint32_t color) {
    if (!pass_open_) return Result<void>::fail(Error::InvalidArg);
    if (cmd_count_ >= MAX_DRAW_CMDS) return Result<void>::fail(Error::Overflow);
    cmds_[cmd_count_++] = {RenderCmdType::DrawDiamond, cx, cy, radius, radius, color, {0}};
    return Result<void>::success();
}

Result<void> VulkanRenderer::push_draw_circle(int32_t cx, int32_t cy, uint32_t radius, uint32_t color) {
    if (!pass_open_) return Result<void>::fail(Error::InvalidArg);
    if (cmd_count_ >= MAX_DRAW_CMDS) return Result<void>::fail(Error::Overflow);
    cmds_[cmd_count_++] = {RenderCmdType::DrawCircle, cx, cy, radius, radius, color, {0}};
    return Result<void>::success();
}

Result<void> VulkanRenderer::push_label(int32_t x, int32_t y, const char* text, uint32_t color) {
    if (!pass_open_) return Result<void>::fail(Error::InvalidArg);
    if (cmd_count_ >= MAX_DRAW_CMDS) return Result<void>::fail(Error::Overflow);
    RenderCommand& c = cmds_[cmd_count_++];
    c.type = RenderCmdType::DrawLabel;
    c.x = x;
    c.y = y;
    c.w = 0;
    c.h = 8U;
    c.color = color;
    size_t i = 0;
    if (text != nullptr) {
        for (; i + 1 < TITLE_MAX_LEN && text[i] != '\0'; ++i) {
            c.text[i] = text[i];
        }
    }
    c.text[i] = '\0';
    c.w = static_cast<uint32_t>(i * 8U);
    return Result<void>::success();
}

void VulkanRenderer::set_pixel_safe(int32_t x, int32_t y, uint32_t color) {
    if (x < 0 || y < 0) return;
    uint32_t ux = static_cast<uint32_t>(x);
    uint32_t uy = static_cast<uint32_t>(y);
    if (ux >= viewport_w_ || uy >= viewport_h_) return;
    backbuffer_[uy * viewport_w_ + ux] = color;
}

void VulkanRenderer::exec_fill_rect(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t color) {
    if (w == 0U || h == 0U) return;
    int32_t x0 = clamp_i32(x, 0, static_cast<int32_t>(viewport_w_));
    int32_t y0 = clamp_i32(y, 0, static_cast<int32_t>(viewport_h_));
    int64_t raw_x1 = static_cast<int64_t>(x) + static_cast<int64_t>(w);
    int64_t raw_y1 = static_cast<int64_t>(y) + static_cast<int64_t>(h);
    int32_t x1 = (raw_x1 > static_cast<int64_t>(viewport_w_)) ? static_cast<int32_t>(viewport_w_) : static_cast<int32_t>(raw_x1);
    int32_t y1 = (raw_y1 > static_cast<int64_t>(viewport_h_)) ? static_cast<int32_t>(viewport_h_) : static_cast<int32_t>(raw_y1);

    for (int32_t py = y0; py < y1; ++py) {
        uint32_t row = static_cast<uint32_t>(py) * viewport_w_;
        for (int32_t px = x0; px < x1; ++px) {
            backbuffer_[row + static_cast<uint32_t>(px)] = color;
        }
    }
}

void VulkanRenderer::exec_draw_rect(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t color) {
    if (w == 0U || h == 0U) return;
    int32_t x1 = x + static_cast<int32_t>(w) - 1;
    int32_t y1 = y + static_cast<int32_t>(h) - 1;
    for (int32_t px = x; px <= x1; ++px) {
        set_pixel_safe(px, y, color);
        set_pixel_safe(px, y1, color);
    }
    for (int32_t py = y; py <= y1; ++py) {
        set_pixel_safe(x, py, color);
        set_pixel_safe(x1, py, color);
    }
}

void VulkanRenderer::exec_draw_circle(int32_t cx, int32_t cy, uint32_t radius, uint32_t color) {
    int32_t r = static_cast<int32_t>(clamp_u32(radius, 0U, 64U));
    int32_t r2 = r * r;
    for (int32_t dy = -r; dy <= r; ++dy) {
        for (int32_t dx = -r; dx <= r; ++dx) {
            if (dx * dx + dy * dy <= r2) {
                set_pixel_safe(cx + dx, cy + dy, color);
            }
        }
    }
}

void VulkanRenderer::exec_draw_grid(uint32_t step, uint32_t color) {
    for (uint32_t x = 0; x < viewport_w_; x += step) {
        for (uint32_t y = PANEL_HEIGHT; y < viewport_h_; ++y) {
            set_pixel_safe(static_cast<int32_t>(x), static_cast<int32_t>(y), color);
        }
    }
    for (uint32_t y = PANEL_HEIGHT; y < viewport_h_; y += step) {
        for (uint32_t x = 0; x < viewport_w_; ++x) {
            set_pixel_safe(static_cast<int32_t>(x), static_cast<int32_t>(y), color);
        }
    }
}

void VulkanRenderer::exec_draw_hud_brackets(int32_t x, int32_t y, uint32_t w, uint32_t h, uint32_t arm, uint32_t color) {
    if (w < arm * 2U || h < arm * 2U) return;
    int32_t x1 = x + static_cast<int32_t>(w) - 1;
    int32_t y1 = y + static_cast<int32_t>(h) - 1;
    int32_t a = static_cast<int32_t>(arm);
    for (int32_t i = 0; i < a; ++i) {
        set_pixel_safe(x + i, y, color);
        set_pixel_safe(x, y + i, color);
        set_pixel_safe(x1 - i, y, color);
        set_pixel_safe(x1, y + i, color);
        set_pixel_safe(x + i, y1, color);
        set_pixel_safe(x, y1 - i, color);
        set_pixel_safe(x1 - i, y1, color);
        set_pixel_safe(x1, y1 - i, color);
    }
}

void VulkanRenderer::exec_draw_diamond(int32_t cx, int32_t cy, uint32_t radius, uint32_t color) {
    int32_t r = static_cast<int32_t>(clamp_u32(radius, 1U, 32U));
    for (int32_t dy = -r; dy <= r; ++dy) {
        int32_t abs_dy = (dy < 0) ? -dy : dy;
        int32_t span = r - abs_dy;
        for (int32_t dx = -span; dx <= span; ++dx) {
            set_pixel_safe(cx + dx, cy + dy, color);
        }
    }
}

Result<void> VulkanRenderer::submit_and_present() {
    if (!pass_open_) return Result<void>::fail(Error::InvalidArg);
    last_dirty_ = {0, 0, 0U, 0U, false};

    for (size_t i = 0; i < cmd_count_; ++i) {
        const RenderCommand& cmd = cmds_[i];
        switch (cmd.type) {
            case RenderCmdType::Clear: {
                size_t total = static_cast<size_t>(viewport_w_) * static_cast<size_t>(viewport_h_);
                for (size_t p = 0; p < total; ++p) {
                    backbuffer_[p] = cmd.color;
                }
                mark_dirty(0, 0, viewport_w_, viewport_h_);
                break;
            }
            case RenderCmdType::FillRect:
                exec_fill_rect(cmd.x, cmd.y, cmd.w, cmd.h, cmd.color);
                mark_dirty(cmd.x, cmd.y, cmd.w, cmd.h);
                break;
            case RenderCmdType::DrawRect:
                exec_draw_rect(cmd.x, cmd.y, cmd.w, cmd.h, cmd.color);
                mark_dirty(cmd.x, cmd.y, cmd.w, cmd.h);
                break;
            case RenderCmdType::DrawCircle:
                exec_draw_circle(cmd.x, cmd.y, cmd.w, cmd.color);
                mark_dirty(cmd.x - static_cast<int32_t>(cmd.w), cmd.y - static_cast<int32_t>(cmd.w), cmd.w * 2U + 1U, cmd.w * 2U + 1U);
                break;
            case RenderCmdType::DrawGrid:
                exec_draw_grid(cmd.w, cmd.color);
                mark_dirty(0, static_cast<int32_t>(PANEL_HEIGHT), viewport_w_, viewport_h_ - PANEL_HEIGHT);
                break;
            case RenderCmdType::DrawHudBrackets:
                exec_draw_hud_brackets(cmd.x, cmd.y, cmd.w, cmd.h, static_cast<uint8_t>(cmd.text[0]), cmd.color);
                mark_dirty(cmd.x, cmd.y, cmd.w, cmd.h);
                break;
            case RenderCmdType::DrawDiamond:
                exec_draw_diamond(cmd.x, cmd.y, cmd.w, cmd.color);
                mark_dirty(cmd.x - static_cast<int32_t>(cmd.w), cmd.y - static_cast<int32_t>(cmd.w), cmd.w * 2U + 1U, cmd.w * 2U + 1U);
                break;
            case RenderCmdType::DrawLabel:
                for (size_t ch = 0; ch < TITLE_MAX_LEN && cmd.text[ch] != '\0'; ++ch) {
                    int32_t gx = cmd.x + static_cast<int32_t>(ch * 8U);
                    exec_fill_rect(gx, cmd.y, 6U, 8U, cmd.color);
                }
                mark_dirty(cmd.x, cmd.y, cmd.w, cmd.h);
                break;
        }
    }

    pass_open_ = false;
    frame_id_++;
    return Result<void>::success();
}

uint32_t VulkanRenderer::sample_pixel(uint32_t x, uint32_t y) const {
    if (x >= viewport_w_ || y >= viewport_h_) return 0U;
    return backbuffer_[y * viewport_w_ + x];
}

} // namespace nova::gui
