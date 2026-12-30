use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{ERROR_TIMEOUT, GetLastError, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetLastActivePopup, IsIconic, PostMessageW, SHOW_WINDOW_CMD, SMTO_NORMAL,
    SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageTimeoutW,
    SetForegroundWindow, SetWindowPos, ShowWindowAsync, WM_CLOSE, WM_NULL,
};

use super::models::{WindowId, WindowInfo};
use super::process_inspector::ProcessInspector;
use super::window_finder::WindowFinder;
use crate::geometry::Area;
use crate::input::InputDriver;

pub struct WindowController;

impl WindowController {
    const ACTIVATION_ATTEMPTS: u32 = 5;
    const CHECKS_PER_ATTEMPT: u32 = 10;
    const CHECK_INTERVAL: Duration = Duration::from_millis(20);
    const ANSWER_TIME_OF_FREE_APP_MS: u32 = 40;

    pub fn activate(id: WindowId) -> Result<()> {
        let window = id.handle();
        if unsafe { IsIconic(window) }.as_bool() {
            Self::restore(id);
        }
        for _ in 0..Self::ACTIVATION_ATTEMPTS {
            if Self::is_in_front(id) {
                Self::wait_until(|| !WindowFinder::is_on_another_desktop(window));
                return Ok(());
            }
            InputDriver::send_motionless_input();
            unsafe {
                let receiver = if WindowFinder::is_blocked_by_dialog(id) {
                    GetLastActivePopup(window)
                } else {
                    window
                };
                let _ = SetForegroundWindow(receiver);
            }
            let does_app_keep_own_dialog_in_front = || WindowFinder::is_owned_by(Self::front(), id);
            if Self::wait_until(|| Self::is_in_front(id)) || does_app_keep_own_dialog_in_front() {
                Self::wait_until(|| !WindowFinder::is_on_another_desktop(window));
                return Ok(());
            }
            if WindowFinder::is_part_of_shell(Self::front()) {
                InputDriver::switch_to_next_window();
                Self::wait_until(|| !WindowFinder::is_part_of_shell(Self::front()));
            }
        }
        let blocker = WindowFinder::active().with_context(|| {
            format!(
                "Windows did not bring {id} to the front; the lock screen or a UAC prompt may be showing, which only the user can deal with"
            )
        })?;
        bail!("Windows kept {blocker} in front of {id}")
    }

    pub fn is_busy(id: WindowId) -> bool {
        let answer = unsafe {
            SendMessageTimeoutW(
                id.handle(),
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_NORMAL,
                Self::ANSWER_TIME_OF_FREE_APP_MS,
                None,
            )
        };
        answer.0 == 0 && unsafe { GetLastError() } == ERROR_TIMEOUT
    }

    pub fn accepts_input(window: &WindowInfo) -> bool {
        !window.process.runs_as_administrator || Self::has_administrator_rights()
    }

    pub fn has_administrator_rights() -> bool {
        ProcessInspector::this_process_runs_as_administrator()
    }

    pub fn close(id: WindowId) -> Result<()> {
        unsafe { PostMessageW(Some(id.handle()), WM_CLOSE, WPARAM(0), LPARAM(0)) }
            .with_context(|| format!("window {id} could not be closed"))
    }

    pub fn minimize(id: WindowId) {
        Self::show(id, SW_MINIMIZE);
        Self::wait_until(|| unsafe { IsIconic(id.handle()) }.as_bool());
    }

    pub fn maximize(id: WindowId) {
        Self::show(id, SW_MAXIMIZE);
    }

    pub fn restore(id: WindowId) {
        Self::show(id, SW_RESTORE);
        Self::wait_until(|| !unsafe { IsIconic(id.handle()) }.as_bool());
    }

    pub fn place(id: WindowId, wanted: Area) -> Result<()> {
        let window = id.handle();
        let visible = WindowFinder::visible_area(window);
        let outer = Area::from(WindowFinder::outer_rect(window));
        unsafe {
            SetWindowPos(
                window,
                None,
                wanted.left - (visible.left - outer.left),
                wanted.top - (visible.top - outer.top),
                wanted.width + (outer.width - visible.width),
                wanted.height + (outer.height - visible.height),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        }
        .with_context(|| format!("window {id} could not be moved"))
    }

    fn show(id: WindowId, command: SHOW_WINDOW_CMD) {
        unsafe {
            let _ = ShowWindowAsync(id.handle(), command);
        }
    }

    fn is_in_front(id: WindowId) -> bool {
        let front = Self::front();
        let speaks_for_window =
            || WindowFinder::is_blocked_by_dialog(id) || WindowFinder::is_popup(front);
        front == id || (WindowFinder::is_owned_by(front, id) && speaks_for_window())
    }

    fn front() -> WindowId {
        unsafe { GetForegroundWindow() }.into()
    }

    fn wait_until(is_done: impl Fn() -> bool) -> bool {
        (0..Self::CHECKS_PER_ATTEMPT).any(|_| {
            is_done() || {
                thread::sleep(Self::CHECK_INTERVAL);
                false
            }
        })
    }
}
