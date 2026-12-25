use std::sync::OnceLock;

use anyhow::Result;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::System::Threading::{ResetEvent, SetEvent, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK};
use windows::core::w;

use super::shared_objects::SharedObjects;

static EVENT_SHARED_BY_EVERY_AGENT: OnceLock<usize> = OnceLock::new();

pub struct BlockSwitch;

impl BlockSwitch {
    pub const HOTKEY: &'static str = "Ctrl+Alt+Esc";

    pub fn prepare() -> Result<()> {
        if EVENT_SHARED_BY_EVERY_AGENT.get().is_none() {
            let event = SharedObjects::event(w!("Local\\windows-control-mcp-blocked"))?;
            let _ = EVENT_SHARED_BY_EVERY_AGENT.set(event.0 as usize);
        }
        Ok(())
    }

    pub fn is_on() -> bool {
        Self::event().is_some_and(|event| unsafe { WaitForSingleObject(event, 0) } == WAIT_OBJECT_0)
    }

    pub fn flip() {
        let Some(event) = Self::event() else {
            return;
        };
        unsafe {
            if Self::is_on() {
                let _ = ResetEvent(event);
                let _ = MessageBeep(MB_OK);
            } else {
                let _ = SetEvent(event);
                let _ = MessageBeep(MB_ICONERROR);
            }
        }
    }

    fn event() -> Option<HANDLE> {
        EVENT_SHARED_BY_EVERY_AGENT
            .get()
            .map(|&address| HANDLE(address as *mut _))
    }
}
