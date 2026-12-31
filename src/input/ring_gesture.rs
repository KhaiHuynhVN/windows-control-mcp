use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};

use anyhow::{Context, Result};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, HOOKPROC, MSLLHOOKSTRUCT, WH_MOUSE_LL, WINDOWS_HOOK_ID,
    WM_LBUTTONDOWN,
};

use super::click_series::{Click, ClickSeries};
use super::hook_thread::HookThread;
use super::input_driver::InputDriver;
use super::user_guard::UserGuard;
use crate::geometry::Point;

static MOUSE_HOOK: [(WINDOWS_HOOK_ID, HOOKPROC); 1] = [(WH_MOUSE_LL, Some(RingGesture::on_mouse))];
static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

struct Listener {
    rings: mpsc::Sender<Point>,
    clicks: ClickSeries,
}

pub struct RingGesture {
    hook: Option<HookThread>,
}

impl RingGesture {
    const KEYS: [VIRTUAL_KEY; 2] = [VK_CONTROL, VK_MENU];

    pub fn listen(rings: mpsc::Sender<Point>) -> Result<Self> {
        let mut gesture = Self { hook: None };
        gesture.replace_hook_that_windows_may_have_dropped()?;
        *Self::listener() = Some(Listener {
            rings,
            clicks: ClickSeries::default(),
        });
        Ok(gesture)
    }

    pub fn replace_hook_that_windows_may_have_dropped(&mut self) -> Result<()> {
        let hook_beside_old_one =
            HookThread::start(&MOUSE_HOOK).context("the user could not ring for you")?;
        self.hook = Some(hook_beside_old_one);
        Ok(())
    }

    fn listener() -> MutexGuard<'static, Option<Listener>> {
        LISTENER.lock().unwrap_or_else(PoisonError::into_inner)
    }

    unsafe extern "system" fn on_mouse(code: i32, message: WPARAM, details: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 && message.0 as u32 == WM_LBUTTONDOWN {
            let event = unsafe { &*(details.0 as *const MSLLHOOKSTRUCT) };
            if !UserGuard::is_from_agent(event.dwExtraInfo) {
                Self::note(Click {
                    place: event.pt.into(),
                    time_ms: event.time,
                    is_key_held: Self::is_key_held(),
                });
            }
        }
        unsafe { CallNextHookEx(None, code, message, details) }
    }

    fn note(click: Click) {
        if let Some(listener) = Self::listener().as_mut() {
            let is_ring = listener
                .clicks
                .becomes_ring_with(click, InputDriver::double_click_time());
            if is_ring {
                let _ = listener.rings.send(click.place);
            }
        }
    }

    fn is_key_held() -> bool {
        Self::KEYS
            .iter()
            .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
    }
}

impl Drop for RingGesture {
    fn drop(&mut self) {
        *Self::listener() = None;
    }
}
