use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, EndPaint, InvalidateRect, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, HWND_TOPMOST, KillTimer, MSG, PostMessageW, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetTimer, SetWindowPos, ShowWindow, WM_APP, WM_PAINT,
    WM_TIMER,
};
use windows::core::{PCWSTR, w};

use super::cursor_image_reader::CursorImageReader;
use super::models::{PointerLook, PointerPicture};
use super::pointer_painter::PointerPainter;
use crate::geometry::Point;
use crate::input::InputDriver;
use crate::overlay::OverlayWindow;
use crate::screen::{CursorReader, Monitors};

static WINDOW_ADDRESS: OnceLock<Option<usize>> = OnceLock::new();
static IS_WANTED: AtomicBool = AtomicBool::new(false);

pub struct AgentPointer {
    window: HWND,
    look: Option<PointerLook>,
    picture: Option<PointerPicture>,
    is_visible: bool,
    hide_at: Option<Instant>,
    cursor_place: Point,
    led_at: Option<Instant>,
    taken_by_user_at: Option<Instant>,
}

impl AgentPointer {
    const CLASS: PCWSTR = w!("windows-control-mcp-pointer");
    const SHOW: u32 = WM_APP + 1;
    const HIDE: u32 = WM_APP + 2;
    const LEAD: u32 = WM_APP + 3;
    const TIMER: usize = 1;
    const FOLLOW_INTERVAL_MS: u32 = 15;
    const LINGER: Duration = Duration::from_millis(400);
    const LEAD_LASTS: Duration = Duration::from_millis(60);
    const REST_THAT_RETURNS_CURSOR: Duration = Duration::from_millis(150);
    const JITTER_PIXELS: i32 = 3;

    pub fn show() {
        if !IS_WANTED.swap(true, Ordering::SeqCst) {
            Self::tell(Self::SHOW, InputDriver::cursor());
        }
    }

    pub fn hide() {
        if IS_WANTED.swap(false, Ordering::SeqCst) {
            Self::tell(Self::HIDE, InputDriver::cursor());
        }
    }

    pub fn lead_to(place: Point) {
        if IS_WANTED.load(Ordering::SeqCst) {
            Self::tell(Self::LEAD, place);
        }
    }

    fn tell(message: u32, place: Point) {
        let window_address = WINDOW_ADDRESS.get_or_init(|| {
            let (report, outcome) = mpsc::channel();
            thread::spawn(move || Self::run(&report));
            outcome.recv().ok().flatten()
        });
        if let Some(address) = *window_address {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(address as *mut _)),
                    message,
                    WPARAM(place.x as usize),
                    LPARAM(place.y as isize),
                );
            }
        }
    }

    fn run(report: &mpsc::Sender<Option<usize>>) {
        let creation =
            OverlayWindow::create(Self::CLASS).context("the agent pointer could not be created");
        let window = match creation {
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
            is_visible: false,
            hide_at: None,
            cursor_place: InputDriver::cursor(),
            led_at: None,
            taken_by_user_at: None,
        };
        let _ = report.send(Some(window.0 as usize));
        let mut message = MSG::default();
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
            let place = Point::new(message.wParam.0 as i32, message.lParam.0 as i32);
            match message.message {
                Self::SHOW => pointer.appear_at(place),
                Self::HIDE => pointer.hide_at = Some(Instant::now() + Self::LINGER),
                Self::LEAD => pointer.go_ahead_to(place),
                WM_PAINT if message.hwnd == window => pointer.paint(),
                WM_TIMER => pointer.on_tick(),
                _ => {
                    unsafe { DispatchMessageW(&message) };
                }
            }
        }
    }

    fn appear_at(&mut self, place: Point) {
        self.hide_at = None;
        self.taken_by_user_at = None;
        self.cursor_place = place;
        self.keep_look_up_to_date();
        self.surround(place);
        unsafe {
            SetTimer(
                Some(self.window),
                Self::TIMER,
                Self::FOLLOW_INTERVAL_MS,
                None,
            );
        }
    }

    fn disappear(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.window), Self::TIMER);
        }
        self.set_visible(false);
    }

    fn go_ahead_to(&mut self, place: Point) {
        self.led_at = Some(Instant::now());
        self.taken_by_user_at = None;
        self.cursor_place = place;
        self.surround(place);
    }

    fn on_tick(&mut self) {
        if self.hide_at.is_some_and(|time| Instant::now() >= time) {
            self.disappear();
            return;
        }
        self.keep_look_up_to_date();
        let has_happened_within = |moment: Option<Instant>, duration: Duration| {
            moment.is_some_and(|moment| moment.elapsed() < duration)
        };
        if has_happened_within(self.led_at, Self::LEAD_LASTS) {
            return;
        }
        let place = InputDriver::cursor();
        if self.has_left_its_place(place) {
            self.taken_by_user_at = Some(Instant::now());
        }
        self.cursor_place = place;
        if has_happened_within(self.taken_by_user_at, Self::REST_THAT_RETURNS_CURSOR) {
            self.set_visible(false);
        } else {
            self.surround(place);
        }
    }

    fn has_left_its_place(&self, place: Point) -> bool {
        let distance =
            (place.x - self.cursor_place.x).abs() + (place.y - self.cursor_place.y).abs();
        distance > Self::JITTER_PIXELS
    }

    fn keep_look_up_to_date(&mut self) {
        let wanted_look = PointerLook {
            cursor: CursorReader::shown_image(),
            scale_percent: Monitors::scale_percent_at(self.cursor_place),
        };
        let has_new_look = self.look != Some(wanted_look) && self.change_look(wanted_look).is_ok();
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

    fn surround(&mut self, hot_spot: Point) {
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
        self.set_visible(true);
    }

    fn set_visible(&mut self, is_wanted: bool) {
        if self.is_visible == is_wanted {
            return;
        }
        let command = if is_wanted {
            SW_SHOWNOACTIVATE
        } else {
            SW_HIDE
        };
        unsafe {
            let _ = ShowWindow(self.window, command);
        }
        self.is_visible = is_wanted;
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
