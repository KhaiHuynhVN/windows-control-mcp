use std::ffi::OsStr;
use std::path::Path;

use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CoCreateInstance, IDispatch, IServiceProvider,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    CSIDL_DESKTOP, IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows,
    SID_STopLevelBrowser, SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{BSTR, Interface, Result};

pub struct Explorer;

impl Explorer {
    const DEFAULT_VERB: &'static str = "";

    pub fn start_hidden(program: &Path, arguments: &str, folder: &Path) -> Result<()> {
        let text = |text: &OsStr| VARIANT::from(text.to_string_lossy().as_ref());
        unsafe {
            Self::automation()?.ShellExecute(
                &BSTR::from(program.to_string_lossy().as_ref()),
                &VARIANT::from(arguments),
                &text(folder.as_os_str()),
                &VARIANT::from(Self::DEFAULT_VERB),
                &VARIANT::from(SW_HIDE.0),
            )
        }
    }

    fn automation() -> Result<IShellDispatch2> {
        unsafe {
            let windows: IShellWindows =
                CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let mut desktop_handle = 0;
            let desktop = windows.FindWindowSW(
                &VARIANT::from(CSIDL_DESKTOP as i32),
                &VARIANT::default(),
                SWC_DESKTOP,
                &mut desktop_handle,
                SWFO_NEEDDISPATCH,
            )?;
            let browser: IShellBrowser = desktop
                .cast::<IServiceProvider>()?
                .QueryService(&SID_STopLevelBrowser)?;
            browser
                .QueryActiveShellView()?
                .GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?
                .cast::<IShellFolderViewDual>()?
                .Application()?
                .cast()
        }
    }
}
