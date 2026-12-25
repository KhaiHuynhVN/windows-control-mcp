use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use windows::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};

pub struct ClipboardSession;

impl ClipboardSession {
    const OPEN_ATTEMPTS: u32 = 15;
    const RETRY_INTERVAL: Duration = Duration::from_millis(20);

    pub fn open() -> Result<Self> {
        (0..Self::OPEN_ATTEMPTS)
            .find_map(|_| {
                unsafe { OpenClipboard(None) }
                    .inspect_err(|_| thread::sleep(Self::RETRY_INTERVAL))
                    .ok()
            })
            .map(|()| Self)
            .context("another program is keeping the clipboard locked")
    }
}

impl Drop for ClipboardSession {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
