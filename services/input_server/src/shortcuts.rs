// NOVA_OS - services/input_server/src/shortcuts.rs
// Global System Shortcut Manager (Window Switching, Terminal Toggle, Lock)

#![allow(dead_code)]

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SystemAction {
    SwitchNextWindow,
    SwitchPrevWindow,
    ToggleTerminal,
    ToggleTilingLayout,
    CloseActiveWindow,
    None,
}

pub struct ShortcutManager;

impl ShortcutManager {
    pub fn evaluate(scancode: u8, alt: bool, ctrl: bool, super_key: bool) -> SystemAction {
        let _ = (ctrl, super_key);
        // Alt + Tab (0x0F) -> Switch Window
        if alt && scancode == 0x0F {
            return SystemAction::SwitchNextWindow;
        }

        // Alt + Return (0x1C) -> Toggle Terminal
        if alt && scancode == 0x1C {
            return SystemAction::ToggleTerminal;
        }

        // Alt + T (0x14) -> Toggle Tiling / Floating Layout
        if alt && scancode == 0x14 {
            return SystemAction::ToggleTilingLayout;
        }

        // Alt + Q (0x10) -> Close Active Window
        if alt && scancode == 0x10 {
            return SystemAction::CloseActiveWindow;
        }

        SystemAction::None
    }
}
