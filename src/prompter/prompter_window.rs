use std::iter;
use std::sync::{Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GW_HWNDPREV, GetMessageW, GetWindow, HWND_TOPMOST, IsWindowVisible,
    KillTimer, MSG, PostMessageW, SET_WINDOW_POS_FLAGS, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetTimer, SetWindowPos, ShowWindow, WM_APP, WM_HOTKEY, WM_PAINT,
    WM_TIMER,
};
use windows::core::{PCWSTR, w};

use super::hide_switch::HideSwitch;
use super::hotkeys::Hotkeys;
use super::models::{Command, Order, Sheet, Visibility};
use super::sheet_painter::SheetPainter;
use crate::overlay::OverlayWindow;
use crate::window::WindowFinder;

static WINDOW_ADDRESS: Mutex<Option<usize>> = Mutex::new(None);

pub struct PrompterWindow {
    window: HWND,
    hide_switch: HideSwitch,
    hotkeys: Hotkeys,
    painter: Option<SheetPainter>,
}

impl PrompterWindow {
    const CLASS: PCWSTR = w!("windows-control-mcp-prompter");
    const ORDER: u32 = WM_APP + 1;
    const SCROLL_TIMER: usize = 1;
    const SCROLL_INTERVAL_MS: u32 = 30;
    const STAY_ON_TOP_TIMER: usize = 2;
    const STAY_ON_TOP_INTERVAL_MS: u32 = 500;
    const HIDE_SWITCH_TIMER: usize = 3;
    const HIDE_SWITCH_INTERVAL_MS: u32 = 100;
    const NOTE_ENDS_TIMER: usize = 4;

    pub fn show(sheet: Sheet) -> Result<Visibility> {
        let mut known_address = Self::known_address();
        let address = known_address.map_or_else(Self::open, Ok)?;
        *known_address = Some(address);
        Self::give_order(address, Some(sheet))
    }

    pub fn clear() -> Result<Visibility> {
        Self::known_address().map_or(Ok(Visibility::Absent), |address| {
            Self::give_order(address, None)
        })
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

    fn give_order(address: usize, sheet: Option<Sheet>) -> Result<Visibility> {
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
        let mut prompter = match Self::new() {
            Ok(prompter) => prompter,
            Err(error) => {
                let _ = report.send(Err(error));
                return;
            }
        };
        let window = prompter.window;
        let _ = report.send(Ok(window.0 as usize));
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            match message.message {
                Self::ORDER => prompter.follow_order(message.lParam),
                WM_PAINT if message.hwnd == window => prompter.paint(),
                WM_TIMER if message.wParam.0 == Self::SCROLL_TIMER => prompter.scroll(),
                WM_TIMER if message.wParam.0 == Self::STAY_ON_TOP_TIMER => prompter.stay_on_top(),
                WM_TIMER if message.wParam.0 == Self::HIDE_SWITCH_TIMER => {
                    prompter.follow_hide_switch();
                }
                WM_TIMER if message.wParam.0 == Self::NOTE_ENDS_TIMER => prompter.disappear(),
                WM_HOTKEY => prompter.obey(message.wParam),
                _ => {
                    unsafe { DispatchMessageW(&message) };
                }
            }
        }
    }

    fn new() -> Result<Self> {
        let window = OverlayWindow::create(Self::CLASS)
            .context("the window for the text could not be created")?;
        Ok(Self {
            window,
            hide_switch: HideSwitch::new()?,
            hotkeys: Hotkeys::of(window),
            painter: None,
        })
    }

    fn follow_order(&mut self, order: LPARAM) {
        let Order { sheet, report } = *unsafe { Box::from_raw(order.0 as *mut Order) };
        let outcome = match sheet {
            Some(sheet) => self.appear(sheet),
            None => {
                self.disappear();
                Ok(Visibility::Absent)
            }
        };
        let _ = report.send(outcome);
    }

    fn obey(&mut self, hotkey_id: WPARAM) {
        match Command::with_id(hotkey_id.0) {
            Some(Command::HideOrShow) => {
                self.hide_switch.flip();
                self.follow_hide_switch();
            }
            Some(Command::PageBack) => self.turn(-1),
            Some(Command::PageForward) => self.turn(1),
            None => {}
        }
    }

    fn turn(&mut self, pages: i32) {
        let Some(painter) = &mut self.painter else {
            return;
        };
        if self.hide_switch.is_on() {
            return;
        }
        painter.turn(pages);
        let is_scrolling = painter.is_scrolling();
        self.ask_for_paint();
        if is_scrolling {
            self.start_timer(Self::SCROLL_TIMER, Self::SCROLL_INTERVAL_MS);
        }
    }

    fn ask_for_paint(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.window), None, false);
        }
    }

    fn appear(&mut self, sheet: Sheet) -> Result<Visibility> {
        let (area, stays_for) = (sheet.area, sheet.stays_for);
        let painter = SheetPainter::new(sheet)?;
        OverlayWindow::keep_out_of_captures(self.window)
            .context("the text was not shown, because it could not be kept out of recordings")?;
        let is_scrolling = painter.is_scrolling();
        self.painter = Some(painter);
        unsafe {
            SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                area.left,
                area.top,
                area.width,
                area.height,
                SWP_NOACTIVATE,
            )
            .context("the text could not be shown")?;
        }
        self.ask_for_paint();
        self.start_timer(Self::STAY_ON_TOP_TIMER, Self::STAY_ON_TOP_INTERVAL_MS);
        self.start_timer(Self::HIDE_SWITCH_TIMER, Self::HIDE_SWITCH_INTERVAL_MS);
        if is_scrolling {
            self.start_timer(Self::SCROLL_TIMER, Self::SCROLL_INTERVAL_MS);
        }
        match stays_for {
            Some(time) => self.start_timer(Self::NOTE_ENDS_TIMER, time.as_millis() as u32),
            None => self.stop_timer(Self::NOTE_ENDS_TIMER),
        }
        Ok(self.follow_hide_switch())
    }

    fn follow_hide_switch(&mut self) -> Visibility {
        let Some(painter) = &mut self.painter else {
            return Visibility::Absent;
        };
        self.hotkeys.hold(Command::HideOrShow);
        [Command::PageBack, Command::PageForward]
            .into_iter()
            .for_each(|command| {
                if painter.has_pages() {
                    self.hotkeys.hold(command);
                } else {
                    self.hotkeys.release(command);
                }
            });
        let is_on_screen = unsafe { IsWindowVisible(self.window) }.as_bool();
        if self.hide_switch.is_on() {
            painter.pause_scrolling();
            if is_on_screen {
                self.leave_screen();
            }
            return Visibility::HiddenByUser;
        }
        painter.resume_scrolling();
        if !is_on_screen {
            self.put_on_top(SWP_SHOWWINDOW);
        }
        Visibility::Shown
    }

    fn disappear(&mut self) {
        self.painter = None;
        self.stop_timer(Self::SCROLL_TIMER);
        self.stop_timer(Self::STAY_ON_TOP_TIMER);
        self.stop_timer(Self::HIDE_SWITCH_TIMER);
        self.stop_timer(Self::NOTE_ENDS_TIMER);
        self.hotkeys.release_all();
        self.leave_screen();
    }

    fn leave_screen(&self) {
        unsafe {
            let _ = ShowWindow(self.window, SW_HIDE);
        }
    }

    fn scroll(&mut self) {
        let Some(painter) = &mut self.painter else {
            return;
        };
        let has_moved = painter.scroll_to_now();
        let is_scrolling = painter.is_scrolling();
        if has_moved {
            self.ask_for_paint();
        }
        if !is_scrolling {
            self.stop_timer(Self::SCROLL_TIMER);
        }
    }

    fn stay_on_top(&self) {
        let is_below_an_app = iter::successors(Self::window_above(self.window), |&window| {
            Self::window_above(window)
        })
        .any(|window| WindowFinder::is_open_main_window(window.into()));
        if is_below_an_app {
            self.put_on_top(SET_WINDOW_POS_FLAGS::default());
        }
    }

    fn put_on_top(&self, other_changes: SET_WINDOW_POS_FLAGS) {
        unsafe {
            let _ = SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | other_changes,
            );
        }
    }

    fn window_above(window: HWND) -> Option<HWND> {
        unsafe { GetWindow(window, GW_HWNDPREV) }
            .ok()
            .filter(|above| !above.is_invalid())
    }

    fn start_timer(&self, timer: usize, interval_ms: u32) {
        unsafe {
            SetTimer(Some(self.window), timer, interval_ms, None);
        }
    }

    fn stop_timer(&self, timer: usize) {
        unsafe {
            let _ = KillTimer(Some(self.window), timer);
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
