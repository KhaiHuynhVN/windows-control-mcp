use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DwmEnableBlurBehindWindow,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateRectRgn, DeleteObject, EndPaint, InvalidateRect, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_TOPMOST, KillTimer,
    LWA_ALPHA, MSG, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
    WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::cursor_image_reader::CursorImageReader;
use super::models::{PointerLook, PointerPicture};
use super::pointer_painter::PointerPainter;
use super::system_cursor::SystemCursor;
use crate::geometry::Point;
use crate::input::InputDriver;
use crate::screen::{CursorReader, Monitors};
use crate::window::{WindowBand, WindowFinder};

static WINDOW_ADDRESS: OnceLock<Option<usize>> = OnceLock::new();
static IS_WANTED: AtomicBool = AtomicBool::new(false);

pub struct AgentPointer {
    window: HWND,
    look: Option<PointerLook>,
    picture: Option<PointerPicture>,
    hide_at: Option<Instant>,
    system_cursor: SystemCursor,
}

impl AgentPointer {
    const CLASS: PCWSTR = w!("windows-control-mcp-pointer");
    const SHOW: u32 = WM_APP + 1;
    const HIDE: u32 = WM_APP + 2;
    const TIMER: usize = 1;
    const FOLLOW_INTERVAL_MS: u32 = 15;
    const LINGER: Duration = Duration::from_millis(400);

    pub fn show() {
        if !IS_WANTED.swap(true, Ordering::SeqCst) {
            Self::tell(Self::SHOW);
        }
    }

    pub fn hide() {
        if IS_WANTED.swap(false, Ordering::SeqCst) {
            Self::tell(Self::HIDE);
        }
    }

    fn tell(message: u32) {
        let window_address = WINDOW_ADDRESS.get_or_init(|| {
            let (report, outcome) = mpsc::channel();
            thread::spawn(move || Self::run(&report));
            outcome.recv().ok().flatten()
        });
        if let Some(address) = *window_address {
            unsafe {
                let _ = PostMessageW(Some(HWND(address as *mut _)), message, WPARAM(0), LPARAM(0));
            }
        }
    }

    fn run(report: &mpsc::Sender<Option<usize>>) {
        let window = match Self::create_window() {
            Ok(window) => window,
            Err(error) => {
                eprintln!("{error:#}");
                let _ = report.send(None);
                return;
            }
        };
        let mut pointer = Self {
            window,
            look: None,
            picture: None,
            hide_at: None,
            system_cursor: SystemCursor::new(),
        };
        let _ = report.send(Some(window.0 as usize));
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            match message.message {
                Self::SHOW => pointer.appear(),
                Self::HIDE => pointer.hide_at = Some(Instant::now() + Self::LINGER),
                WM_PAINT if message.hwnd == window => pointer.paint(),
                WM_TIMER => pointer.on_tick(),
                _ => {
                    unsafe { DispatchMessageW(&message) };
                }
            }
        }
    }

    fn create_window() -> Result<HWND> {
        unsafe {
            let module = GetModuleHandleW(None).context("the program has no module handle")?;
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(Self::on_message),
                hInstance: module.into(),
                lpszClassName: Self::CLASS,
                ..Default::default()
            });
            let window = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                Self::CLASS,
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
            .context("the agent pointer could not be created")?;
            Self::keep_out_of_captures(window)
                .context("the agent pointer could not be kept out of captures")?;
            Self::allow_opacity_per_pixel(window)
                .context("the agent pointer could not be made transparent")?;
            Ok(window)
        }
    }

    fn keep_out_of_captures(window: HWND) -> windows::core::Result<()> {
        unsafe {
            SetLayeredWindowAttributes(window, COLORREF(0), u8::MAX, LWA_ALPHA)?;
            SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE)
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

    fn appear(&mut self) {
        self.hide_at = None;
        self.follow_cursor();
        unsafe {
            let _ = ShowWindow(self.window, SW_SHOWNOACTIVATE);
            SetTimer(
                Some(self.window),
                Self::TIMER,
                Self::FOLLOW_INTERVAL_MS,
                None,
            );
        }
        self.keep_one_cursor_visible();
    }

    fn disappear(&mut self) {
        self.system_cursor.show();
        unsafe {
            let _ = KillTimer(Some(self.window), Self::TIMER);
            let _ = ShowWindow(self.window, SW_HIDE);
        }
    }

    fn on_tick(&mut self) {
        if self.hide_at.is_some_and(|time| Instant::now() >= time) {
            self.disappear();
            return;
        }
        self.follow_cursor();
        self.keep_one_cursor_visible();
    }

    fn keep_one_cursor_visible(&mut self) {
        let is_covered = WindowFinder::id_at(InputDriver::cursor())
            .is_some_and(WindowBand::is_above_normal_windows);
        if self.look.is_some() && !is_covered {
            self.system_cursor.hide();
        } else {
            self.system_cursor.show();
        }
    }

    fn follow_cursor(&mut self) {
        let position = InputDriver::cursor();
        let wanted_look = PointerLook {
            cursor: CursorReader::shown_image(),
            scale_percent: Monitors::scale_percent_at(position),
        };
        let has_new_look = self.look != Some(wanted_look) && self.change_look(wanted_look).is_ok();
        self.move_window_around(position);
        if has_new_look {
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
            }
        }
    }

    fn change_look(&mut self, look: PointerLook) -> Result<()> {
        let cursor = look
            .cursor
            .map(|cursor| CursorImageReader::read(cursor, look.scale_percent))
            .transpose()?;
        self.picture = Some(PointerPainter::paint(cursor.as_ref(), look.scale_percent)?);
        self.look = Some(look);
        Ok(())
    }

    fn move_window_around(&self, hot_spot: Point) {
        let Some(picture) = &self.picture else {
            return;
        };
        let area = picture.area_around_hot_spot;
        unsafe {
            let _ = SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                hot_spot.x + area.left,
                hot_spot.y + area.top,
                area.width,
                area.height,
                SWP_NOACTIVATE,
            );
        }
    }

    fn paint(&self) {
        let mut job = PAINTSTRUCT::default();
        unsafe {
            let screen = BeginPaint(self.window, &mut job);
            if let Some(picture) = &self.picture {
                let _ = BitBlt(
                    screen,
                    0,
                    0,
                    picture.area_around_hot_spot.width,
                    picture.area_around_hot_spot.height,
                    Some(picture.canvas.context()),
                    0,
                    0,
                    SRCCOPY,
                );
            }
            let _ = EndPaint(self.window, &job);
        }
    }
}
