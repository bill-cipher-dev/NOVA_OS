// NOVA_OS - services/input_server/src/event_router.rs
// Central Input Event Router: Dispatches Keyboard/Mouse Events to Focused Window

#![allow(dead_code)]

#[derive(Copy, Clone, Debug)]
pub struct InputEvent {
    pub event_type: u32,
    pub keycode: u32,
    pub modifiers: u32,
    pub mouse_x: i32,
    pub mouse_y: i32,
    pub buttons: u32,
}

pub struct EventRouter {
    pub focused_surface_id: Option<u32>,
}

impl EventRouter {
    pub const fn new() -> Self {
        Self {
            focused_surface_id: None,
        }
    }

    pub fn set_focus(&mut self, surface_id: u32) {
        self.focused_surface_id = Some(surface_id);
    }

    pub fn dispatch(&self, _event: &InputEvent) -> bool {
        if let Some(_target_id) = self.focused_surface_id {
            // Forward event over IPC to the target process owning surface_id
            true
        } else {
            false
        }
    }
}
