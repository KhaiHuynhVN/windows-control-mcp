use std::collections::HashSet;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, FindWindowExW};
use windows::core::{BOOL, PCWSTR};

pub struct WindowStack;

impl WindowStack {
    pub fn front_to_back() -> Vec<HWND> {
        let of_apps = Self::of_apps_front_to_back();
        let with_system_panels = Self::with_system_panels();
        let has_missed_some = of_apps
            .iter()
            .any(|handle| !with_system_panels.contains(handle));
        if has_missed_some {
            of_apps
        } else {
            with_system_panels
        }
    }

    pub fn of_apps_front_to_back() -> Vec<HWND> {
        let mut handles: Vec<HWND> = Vec::new();
        unsafe {
            let _ = EnumWindows(
                Some(Self::remember_handle),
                LPARAM(&raw mut handles as isize),
            );
        }
        handles
    }

    fn with_system_panels() -> Vec<HWND> {
        let mut listed = HashSet::new();
        std::iter::successors(Self::next_after(None), |&handle| {
            Self::next_after(Some(handle))
        })
        .take_while(|handle| listed.insert(handle.0))
        .collect()
    }

    fn next_after(previous: Option<HWND>) -> Option<HWND> {
        unsafe { FindWindowExW(None, previous, PCWSTR::null(), PCWSTR::null()) }.ok()
    }

    unsafe extern "system" fn remember_handle(handle: HWND, handles: LPARAM) -> BOOL {
        let handles = unsafe { &mut *(handles.0 as *mut Vec<HWND>) };
        handles.push(handle);
        true.into()
    }
}
