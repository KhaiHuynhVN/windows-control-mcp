use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, MONITORINFOF_PRIMARY, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};
use windows::core::BOOL;

use super::models::Monitor;
use crate::geometry::{Area, Point};

pub struct Monitors;

impl Monitors {
    const DPI_AT_FULL_SCALE: u32 = 96;

    pub fn list() -> Vec<Monitor> {
        let mut handles: Vec<HMONITOR> = Vec::new();
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(Self::remember_handle),
                LPARAM(&raw mut handles as isize),
            );
        }
        let mut monitors: Vec<Monitor> = handles.into_iter().filter_map(Self::describe).collect();
        monitors.sort_by_key(|monitor| (!monitor.is_primary, monitor.area.left, monitor.area.top));
        monitors
            .into_iter()
            .enumerate()
            .map(|(position, monitor)| Monitor {
                index: position + 1,
                ..monitor
            })
            .collect()
    }

    pub fn whole_desktop() -> Area {
        unsafe {
            Area::new(
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        }
    }

    pub fn part_shown_when_maximized(window: HWND, area: Area) -> Area {
        let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
        Self::info(monitor)
            .and_then(|info| {
                let whole_monitor = Area::from(info.rcMonitor);
                let is_full_screen = area.enclosing(whole_monitor) == area;
                let room = if is_full_screen {
                    whole_monitor
                } else {
                    Area::from(info.rcWork)
                };
                area.intersection(room)
            })
            .unwrap_or(area)
    }

    pub fn scale_percent_at(point: Point) -> u32 {
        Self::scale_percent(unsafe { MonitorFromPoint(point.into(), MONITOR_DEFAULTTONEAREST) })
    }

    pub const fn dpi_at_scale(scale_percent: u32) -> u32 {
        scale_percent * Self::DPI_AT_FULL_SCALE / 100
    }

    pub fn scale_percent_of(window: HWND) -> u32 {
        Self::scale_percent(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) })
    }

    pub fn scale_percent_drawn_by(window: HWND) -> u32 {
        let own_dpi = unsafe { GetDpiForWindow(window) };
        if own_dpi == 0 {
            return Self::scale_percent_of(window);
        }
        own_dpi * 100 / Self::DPI_AT_FULL_SCALE
    }

    fn describe(handle: HMONITOR) -> Option<Monitor> {
        Self::info(handle).map(|info| Monitor {
            index: 0,
            area: info.rcMonitor.into(),
            work_area: info.rcWork.into(),
            scale_percent: Self::scale_percent(handle),
            is_primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        })
    }

    fn info(handle: HMONITOR) -> Option<MONITORINFO> {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetMonitorInfoW(handle, &mut info) }
            .as_bool()
            .then_some(info)
    }

    fn scale_percent(handle: HMONITOR) -> u32 {
        let (mut horizontal_dpi, mut vertical_dpi) =
            (Self::DPI_AT_FULL_SCALE, Self::DPI_AT_FULL_SCALE);
        unsafe {
            let _ = GetDpiForMonitor(
                handle,
                MDT_EFFECTIVE_DPI,
                &mut horizontal_dpi,
                &mut vertical_dpi,
            );
        }
        horizontal_dpi * 100 / Self::DPI_AT_FULL_SCALE
    }

    unsafe extern "system" fn remember_handle(
        handle: HMONITOR,
        _context: HDC,
        _clip: *mut RECT,
        handles: LPARAM,
    ) -> BOOL {
        let handles = unsafe { &mut *(handles.0 as *mut Vec<HMONITOR>) };
        handles.push(handle);
        true.into()
    }
}
