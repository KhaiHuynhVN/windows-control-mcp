use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
};

use super::models::Command;

pub struct Hotkeys {
    window: HWND,
    held: Vec<Command>,
}

impl Hotkeys {
    pub const fn of(window: HWND) -> Self {
        Self {
            window,
            held: Vec::new(),
        }
    }

    pub fn hold(&mut self, command: Command) {
        if self.held.contains(&command) {
            return;
        }
        let outcome = unsafe {
            RegisterHotKey(
                Some(self.window),
                command.id(),
                MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                u32::from(command.key().0),
            )
        };
        if outcome.is_ok() {
            self.held.push(command);
        }
    }

    pub fn release(&mut self, command: Command) {
        if self.held.contains(&command) {
            unsafe {
                let _ = UnregisterHotKey(Some(self.window), command.id());
            }
            self.held.retain(|&held| held != command);
        }
    }

    pub fn release_all(&mut self) {
        self.held
            .clone()
            .into_iter()
            .for_each(|command| self.release(command));
    }
}
