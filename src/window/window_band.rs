use std::mem;
use std::sync::OnceLock;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{BOOL, s, w};

use super::models::WindowId;

type ReadBand = unsafe extern "system" fn(HWND, *mut u32) -> BOOL;

static BAND_READER: OnceLock<Option<ReadBand>> = OnceLock::new();

pub struct WindowBand;

impl WindowBand {
    const NORMAL_WINDOWS: u32 = 1;

    pub fn is_above_normal_windows(window: WindowId) -> bool {
        let Some(read_band) = BAND_READER.get_or_init(Self::find_reader) else {
            return false;
        };
        let mut band = 0;
        unsafe { read_band(window.handle(), &mut band) }.as_bool() && band > Self::NORMAL_WINDOWS
    }

    fn find_reader() -> Option<ReadBand> {
        unsafe {
            let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
            GetProcAddress(user32, s!("GetWindowBand"))
                .map(|function| mem::transmute::<_, ReadBand>(function))
        }
    }
}
