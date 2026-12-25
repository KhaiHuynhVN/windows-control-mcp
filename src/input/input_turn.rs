use std::time::Duration;

use anyhow::{Result, ensure};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{ReleaseMutex, WaitForSingleObject};
use windows::core::w;

use super::pacer::Pacer;
use super::shared_objects::SharedObjects;

pub struct InputTurn {
    mutex: HANDLE,
    is_mine: bool,
}

impl InputTurn {
    const LONGEST_QUEUE: Duration = Duration::from_secs(30);
    const CHECK_INTERVAL: Duration = Duration::from_millis(50);

    pub fn take(pacer: &Pacer) -> Result<Self> {
        let mut turn = Self {
            mutex: SharedObjects::mutex(w!("Local\\windows-control-mcp-turn"))?,
            is_mine: false,
        };
        turn.is_mine = pacer.wait_until(Self::LONGEST_QUEUE, Self::CHECK_INTERVAL, || {
            matches!(
                unsafe { WaitForSingleObject(turn.mutex, 0) },
                WAIT_OBJECT_0 | WAIT_ABANDONED
            )
        })?;
        ensure!(
            turn.is_mine,
            "another agent has been using the mouse and keyboard for {} s; try again later",
            Self::LONGEST_QUEUE.as_secs()
        );
        Ok(turn)
    }
}

impl Drop for InputTurn {
    fn drop(&mut self) {
        unsafe {
            if self.is_mine {
                let _ = ReleaseMutex(self.mutex);
            }
            let _ = CloseHandle(self.mutex);
        }
    }
}
