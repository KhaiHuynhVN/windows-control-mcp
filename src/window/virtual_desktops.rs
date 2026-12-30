use std::sync::OnceLock;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};

use crate::element::MtaShared;

static MANAGER: OnceLock<Option<MtaShared<IVirtualDesktopManager>>> = OnceLock::new();

pub struct VirtualDesktops;

impl VirtualDesktops {
    pub fn is_on_another_one(window: HWND) -> bool {
        MANAGER
            .get_or_init(|| {
                unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER) }
                    .ok()
                    .map(MtaShared::new)
            })
            .as_ref()
            .and_then(|manager| unsafe { manager.IsWindowOnCurrentVirtualDesktop(window) }.ok())
            .is_some_and(|is_on_current_one| !is_on_current_one.as_bool())
    }
}
