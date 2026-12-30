use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GA_PARENT, GA_ROOTOWNER, GetAncestor, IsWindowVisible,
};
use windows::core::BOOL;

use super::window_finder::WindowFinder;
use super::window_stack::WindowStack;
use crate::geometry::Area;

pub struct ChildWindows;

impl ChildWindows {
    const WPF_CLASS_PREFIX: &'static str = "HwndWrapper[";
    const CHROMIUM_PAGE_CLASS: &'static str = "Chrome_RenderWidgetHostHWND";
    const CONSOLE_IN_TERMINAL_CLASS: &'static str = "PseudoConsoleWindow";

    pub fn owner_processes(window: HWND) -> Vec<u32> {
        let mut owners: Vec<u32> = std::iter::once(window)
            .chain(Self::descendants(window))
            .map(WindowFinder::process_id)
            .filter(|&owner| owner != 0)
            .collect();
        owners.sort_unstable();
        owners.dedup();
        owners
    }

    pub fn shells_in_terminal(window: HWND) -> Vec<u32> {
        WindowStack::of_apps_front_to_back()
            .into_iter()
            .filter(|&handle| {
                WindowFinder::class_name(handle) == Self::CONSOLE_IN_TERMINAL_CLASS
                    && unsafe { GetAncestor(handle, GA_ROOTOWNER) } == window
            })
            .map(WindowFinder::process_id)
            .collect()
    }

    pub fn has_wpf_content(window: HWND) -> bool {
        Self::is_wpf(window) || Self::descendants(window).into_iter().any(Self::is_wpf)
    }

    pub fn has_chromium_page(window: HWND) -> bool {
        Self::descendants(window)
            .into_iter()
            .any(Self::is_chromium_page)
    }

    pub fn shows_chromium_page(window: HWND) -> bool {
        Self::descendants(window)
            .into_iter()
            .any(|child| Self::is_chromium_page(child) && Self::is_shown(child))
    }

    pub fn largest_without_wpf(window: HWND) -> Vec<HWND> {
        Self::descendants(window)
            .into_iter()
            .filter(|&child| unsafe { GetAncestor(child, GA_PARENT) } == window)
            .filter(|&child| Self::is_shown(child))
            .flat_map(|child| {
                if Self::has_wpf_content(child) {
                    Self::largest_without_wpf(child)
                } else {
                    vec![child]
                }
            })
            .collect()
    }

    fn is_wpf(window: HWND) -> bool {
        WindowFinder::class_name(window).starts_with(Self::WPF_CLASS_PREFIX)
    }

    fn is_chromium_page(window: HWND) -> bool {
        WindowFinder::class_name(window) == Self::CHROMIUM_PAGE_CLASS
    }

    pub fn is_shown(window: HWND) -> bool {
        unsafe { IsWindowVisible(window) }.as_bool()
            && !Area::from(WindowFinder::outer_rect(window)).is_empty()
    }

    pub fn descendants(window: HWND) -> Vec<HWND> {
        let mut handles: Vec<HWND> = Vec::new();
        unsafe {
            let _ = EnumChildWindows(
                Some(window),
                Some(Self::remember_handle),
                LPARAM(&raw mut handles as isize),
            );
        }
        handles
    }

    unsafe extern "system" fn remember_handle(handle: HWND, handles: LPARAM) -> BOOL {
        let handles = unsafe { &mut *(handles.0 as *mut Vec<HWND>) };
        handles.push(handle);
        true.into()
    }
}
