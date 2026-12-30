use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_TOPMOST, KillTimer,
    LWA_ALPHA, MSG, PostMessageW, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
    WDA_EXCLUDEFROMCAPTURE, WM_APP, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::models::{Order, Sheet};
use super::sheet_painter::SheetPainter;

static WINDOW_ADDRESS: Mutex<Option<usize>> = Mutex::new(None);

pub struct PrompterWindow {
    window: HWND,
    painter: Option<SheetPainter>,
}

impl PrompterWindow {
    const CLASS: PCWSTR = w!("windows-control-mcp-prompter");
    const ORDER: u32 = WM_APP + 1;
    const TIMER: usize = 1;
    const SCROLL_INTERVAL_MS: u32 = 30;

    pub fn show(sheet: Sheet) -> Result<()> {
        let mut known_address = Self::known_address();
        let address = known_address.map_or_else(Self::open, Ok)?;
        *known_address = Some(address);
        Self::give_order(address, Some(sheet))
    }

    pub fn clear() -> Result<()> {
        Self::known_address().map_or(Ok(()), |address| Self::give_order(address, None))
    }

    fn known_address() -> MutexGuard<'static, Option<usize>> {
        WINDOW_ADDRESS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn open() -> Result<usize> {
        let (report, outcome) = mpsc::channel();
        thread::spawn(move || Self::run(&report));
        outcome
            .recv()
            .context("the window for the text could not start")?
    }

    fn give_order(address: usize, sheet: Option<Sheet>) -> Result<()> {
        let (report, outcome) = mpsc::channel();
        let order = Box::into_raw(Box::new(Order { sheet, report }));
        unsafe {
            PostMessageW(
                Some(HWND(address as *mut _)),
                Self::ORDER,
                WPARAM(0),
                LPARAM(order as isize),
            )
            .inspect_err(|_| drop(Box::from_raw(order)))
            .context("the window for the text cannot be reached")?;
        }
        outcome.recv().context("the window for the text is gone")?
    }

    fn run(report: &mpsc::Sender<Result<usize>>) {
        let window = match Self::create_window() {
            Ok(window) => window,
            Err(error) => {
                let _ = report.send(Err(error));
                return;
            }
        };
        let _ = report.send(Ok(window.0 as usize));
        let mut prompter = Self {
            window,
            painter: None,
        };
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            match message.message {
                Self::ORDER => prompter.follow_order(message.lParam),
                WM_PAINT if message.hwnd == window => prompter.paint(),
                WM_TIMER => prompter.scroll(),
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
            CreateWindowExW(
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
            .context("the window for the text could not be created")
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

    fn follow_order(&mut self, order: LPARAM) {
        let Order { sheet, report } = *unsafe { Box::from_raw(order.0 as *mut Order) };
        let outcome = match sheet {
            Some(sheet) => self.appear(sheet),
            None => {
                self.disappear();
                Ok(())
            }
        };
        let _ = report.send(outcome);
    }

    fn appear(&mut self, sheet: Sheet) -> Result<()> {
        let (area, opacity) = (sheet.area, sheet.opacity);
        let painter = SheetPainter::new(sheet)?;
        self.keep_out_of_captures(opacity)
            .context("the text was not shown, because it could not be kept out of recordings")?;
        let has_more_to_scroll = painter.has_more_to_scroll();
        self.painter = Some(painter);
        unsafe {
            SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                area.left,
                area.top,
                area.width,
                area.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .context("the text could not be shown")?;
            let _ = InvalidateRect(Some(self.window), None, false);
            if has_more_to_scroll {
                SetTimer(
                    Some(self.window),
                    Self::TIMER,
                    Self::SCROLL_INTERVAL_MS,
                    None,
                );
            }
        }
        Ok(())
    }

    fn keep_out_of_captures(&self, opacity: u8) -> windows::core::Result<()> {
        unsafe {
            SetLayeredWindowAttributes(self.window, COLORREF(0), opacity, LWA_ALPHA)?;
            SetWindowDisplayAffinity(self.window, WDA_EXCLUDEFROMCAPTURE)
        }
    }

    fn disappear(&mut self) {
        self.painter = None;
        self.stop_scrolling();
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
        }
    }

    fn scroll(&mut self) {
        let Some(painter) = &mut self.painter else {
            return;
        };
        if painter.scroll_to_now() {
            unsafe {
                let _ = InvalidateRect(Some(self.window), None, false);
            }
        }
        if !painter.has_more_to_scroll() {
            self.stop_scrolling();
        }
    }

    fn stop_scrolling(&self) {
        unsafe {
            let _ = KillTimer(Some(self.window), Self::TIMER);
        }
    }

    fn paint(&mut self) {
        let mut job = PAINTSTRUCT::default();
        unsafe {
            let screen = BeginPaint(self.window, &mut job);
            if let Some(painter) = &mut self.painter {
                painter.paint_onto(screen);
            }
            let _ = EndPaint(self.window, &job);
        }
    }
}
