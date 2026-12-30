use std::sync::OnceLock;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{CUIAutomation8, IUIAutomation2};
use windows::core::Result;

use crate::element::MtaShared;
use crate::text::with_joined_marks;

static AUTOMATION: OnceLock<Option<MtaShared<IUIAutomation2>>> = OnceLock::new();

pub struct SpokenTitle;

impl SpokenTitle {
    const LONGEST_WAIT_FOR_APP_MS: u32 = 300;

    pub fn of(window: HWND) -> Option<String> {
        let automation = AUTOMATION
            .get_or_init(|| Self::automation().ok().map(MtaShared::new))
            .as_ref()?;
        unsafe { automation.ElementFromHandle(window) }
            .and_then(|element| unsafe { element.CurrentName() })
            .ok()
            .map(|name| with_joined_marks(name.display().to_string()))
            .filter(|name| !name.trim().is_empty())
    }

    fn automation() -> Result<IUIAutomation2> {
        unsafe {
            let automation: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            automation.SetConnectionTimeout(Self::LONGEST_WAIT_FOR_APP_MS)?;
            automation.SetTransactionTimeout(Self::LONGEST_WAIT_FOR_APP_MS)?;
            Ok(automation)
        }
    }
}
