use anyhow::Result;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{ResetEvent, SetEvent, WaitForSingleObject};
use windows::core::w;

use crate::input::SharedObjects;

pub struct HideSwitch {
    event_shared_by_every_agent: HANDLE,
}

impl HideSwitch {
    pub fn new() -> Result<Self> {
        Ok(Self {
            event_shared_by_every_agent: SharedObjects::event(w!(
                "Local\\windows-control-mcp-text-hidden"
            ))?,
        })
    }

    pub fn is_on(&self) -> bool {
        unsafe { WaitForSingleObject(self.event_shared_by_every_agent, 0) == WAIT_OBJECT_0 }
    }

    pub fn flip(&self) {
        if self.is_on() {
            self.turn_off();
        } else {
            unsafe {
                let _ = SetEvent(self.event_shared_by_every_agent);
            }
        }
    }

    pub fn turn_off(&self) {
        unsafe {
            let _ = ResetEvent(self.event_shared_by_every_agent);
        }
    }
}

impl Drop for HideSwitch {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.event_shared_by_every_agent);
        }
    }
}
