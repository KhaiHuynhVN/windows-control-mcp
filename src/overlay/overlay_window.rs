use anyhow::{Context, Result};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow,
};
use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, LWA_ALPHA, RegisterClassW, SetLayeredWindowAttributes,
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::PCWSTR;

pub struct OverlayWindow;

impl OverlayWindow {
    pub fn create(class: PCWSTR) -> Result<HWND> {
        let window = Self::create_click_through(class)?;
        Self::keep_out_of_captures(window)
            .context("the window could not be kept out of captures")?;
        Self::allow_opacity_per_pixel(window)
            .context("the window could not be made transparent")?;
        Ok(window)
    }

    pub fn keep_out_of_captures(window: HWND) -> windows::core::Result<()> {
        unsafe {
            SetLayeredWindowAttributes(window, COLORREF(0), u8::MAX, LWA_ALPHA)?;
            SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE)
        }
    }

    fn create_click_through(class: PCWSTR) -> Result<HWND> {
        unsafe {
            let module = GetModuleHandleW(None).context("the program has no module handle")?;
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(Self::on_message),
                hInstance: module.into(),
                lpszClassName: class,
                ..Default::default()
            });
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                class,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(module.into()),
                None,
            )
            .context("Windows did not create the window")
        }
    }

    fn allow_opacity_per_pixel(window: HWND) -> windows::core::Result<()> {
        unsafe {
            let nothing_to_blur = CreateRectRgn(0, 0, -1, -1);
            let outcome = DwmEnableBlurBehindWindow(
                window,
                &DWM_BLURBEHIND {
                    dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                    fEnable: true.into(),
                    hRgnBlur: nothing_to_blur,
                    ..Default::default()
                },
            );
            let _ = DeleteObject(nothing_to_blur.into());
            outcome
        }
    }

    unsafe extern "system" fn on_message(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
}
