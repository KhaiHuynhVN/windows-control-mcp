use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, GA_ROOT, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor,
    GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowDisplayAffinity,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, IsZoomed,
    RealGetWindowClassW, WDA_NONE, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WindowFromPoint,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::models::{AppWindow, WindowId, WindowInfo, WindowPlace, WindowState};
use super::process_inspector::ProcessInspector;
use super::spoken_title::SpokenTitle;
use super::virtual_desktops::VirtualDesktops;
use super::window_stack::WindowStack;
use crate::geometry::{Area, Point};
use crate::screen::Monitors;
use crate::text::{comparable, contains_start_of_words, contains_words, with_joined_marks};

pub struct WindowFinder;

impl WindowFinder {
    pub const ACTIVE: &'static str = "active";
    const TASKBAR: &'static str = "taskbar";
    const TASKBAR_CLASS: PCWSTR = w!("Shell_TrayWnd");
    const MENU_CLASS: &'static str = "#32768";
    const CORE_WINDOW_CLASS: &'static str = "Windows.UI.Core.CoreWindow";
    const LAYER_THAT_CLOSES_PANELS_CLASS: &'static str = "Shell_LightDismissOverlay";
    const DESKTOP_CLASSES: [&'static str; 2] = ["Progman", "WorkerW"];
    const LONGEST_CLASS_NAME: usize = 256;
    const SUGGESTION_COUNT: usize = 15;
    const PROBES_PER_SIDE: i32 = 5;
    const PROGRAM_SUFFIX: &'static str = ".exe";

    pub fn list() -> Vec<WindowInfo> {
        let mut processes = ProcessInspector::default();
        Self::visible_handles()
            .into_iter()
            .chain(Self::handles_on_other_desktops())
            .filter(|&handle| Self::is_worth_naming(handle))
            .map(|handle| Self::inspect(handle, &mut processes))
            .collect()
    }

    pub fn missing_from_picture_of(area: Area) -> Vec<WindowInfo> {
        let mut processes = ProcessInspector::default();
        WindowStack::of_apps_front_to_back()
            .into_iter()
            .filter(|&handle| Self::keeps_out_of_pictures(handle))
            .filter(|&handle| Self::is_shown(handle) && Self::is_worth_naming(handle))
            .filter(|&handle| {
                Self::visible_area(handle)
                    .intersection(area)
                    .is_some_and(|shared| Self::is_on_top_somewhere_in(shared, handle.into()))
            })
            .map(|handle| Self::inspect(handle, &mut processes))
            .collect()
    }

    pub fn visible_ids() -> Vec<WindowId> {
        Self::visible_handles()
            .into_iter()
            .map(WindowId::from)
            .collect()
    }

    pub fn app_window(id: WindowId) -> AppWindow {
        AppWindow {
            id,
            process_id: Self::process_id(id.handle()),
        }
    }

    pub fn window_or_successor(
        window: AppWindow,
        windows_before: &[WindowId],
    ) -> Option<WindowInfo> {
        let handle = window.id.handle();
        let is_shown_on_its_own =
            unsafe { IsWindow(Some(handle)).as_bool() && IsWindowVisible(handle).as_bool() }
                && Self::root_of(handle) == Some(window.id);
        if is_shown_on_its_own {
            return Self::describe(window.id).ok();
        }
        Self::list().into_iter().find(|candidate| {
            candidate.process_id == window.process_id
                && !candidate.is_on_another_desktop
                && Self::has_taskbar_button(candidate.id)
                && !windows_before.contains(&candidate.id)
        })
    }

    pub fn has_taskbar_button(id: WindowId) -> bool {
        let (_, extended_style) = Self::styles(id.handle());
        let is_plain_main_window =
            Self::owner_of(id.handle()).is_none() && extended_style & WS_EX_TOOLWINDOW.0 == 0;
        let is_shell_or_frameless_part = Self::class_name(id.handle()) == Self::CORE_WINDOW_CLASS;
        !is_shell_or_frameless_part
            && (is_plain_main_window || extended_style & WS_EX_APPWINDOW.0 != 0)
    }

    pub fn is_open_main_window(id: WindowId) -> bool {
        unsafe { IsWindowVisible(id.handle()) }.as_bool()
            && Self::has_taskbar_button(id)
            && !Self::is_popup(id)
    }

    pub fn active() -> Option<WindowInfo> {
        Self::active_id().map(|id| Self::inspect(id.handle(), &mut ProcessInspector::default()))
    }

    pub fn active_id() -> Option<WindowId> {
        let handle = unsafe { GetForegroundWindow() };
        (!handle.is_invalid()).then(|| handle.into())
    }

    pub fn is_part_of_shell(id: WindowId) -> bool {
        let belongs_to_taskbar =
            || Self::process_id(id.handle()) == Self::process_id(unsafe { GetShellWindow() });
        !Self::has_taskbar_button(id)
            && (Self::class_name(id.handle()) == Self::CORE_WINDOW_CLASS || belongs_to_taskbar())
    }

    pub fn describe(id: WindowId) -> Result<WindowInfo> {
        if !unsafe { IsWindow(Some(id.handle())) }.as_bool() {
            bail!("window {id} is closed");
        }
        Ok(Self::inspect(id.handle(), &mut ProcessInspector::default()))
    }

    pub fn find(query: &str) -> Result<WindowInfo> {
        if query.eq_ignore_ascii_case(Self::ACTIVE) {
            return Self::active().context("no window is active right now");
        }
        if query.eq_ignore_ascii_case(Self::TASKBAR) {
            return unsafe { FindWindowW(Self::TASKBAR_CLASS, None) }
                .map(|handle| Self::inspect(handle, &mut ProcessInspector::default()))
                .context("the taskbar is not running");
        }
        if let Some(id) = WindowId::parse(query) {
            return Self::describe(id);
        }
        let wanted = comparable(query.trim());
        let windows = Self::list();
        let ways_to_match: [fn(&WindowInfo, &str) -> bool; 4] = [
            |window, wanted| comparable(window.title.trim()) == wanted,
            |window, wanted| contains_words(&comparable(&window.title), wanted),
            |window, wanted| contains_words(&comparable(&window.process.name), wanted),
            |window, wanted| contains_start_of_words(&comparable(&window.title), wanted),
        ];
        ways_to_match
            .iter()
            .find_map(|matches| windows.iter().find(|window| matches(window, &wanted)))
            .cloned()
            .with_context(|| Self::not_found_message(query, &windows))
    }

    pub fn find_without_guessing(query: &str) -> Result<WindowInfo> {
        let is_exact = query.eq_ignore_ascii_case(Self::ACTIVE) || WindowId::parse(query).is_some();
        if is_exact {
            return Self::find(query);
        }
        let wanted = comparable(query.trim());
        let windows = Self::list();
        let matching: Vec<&WindowInfo> = windows
            .iter()
            .filter(|window| {
                let program = comparable(&window.process.name);
                comparable(window.title.trim()) == wanted
                    || program == wanted
                    || program.strip_suffix(Self::PROGRAM_SUFFIX) == Some(wanted.as_str())
            })
            .collect();
        match matching.as_slice() {
            [only] => Ok((*only).clone()),
            [] => {
                let mut partly_matching = windows
                    .iter()
                    .filter(|window| contains_words(&comparable(&window.title), &wanted))
                    .peekable();
                if partly_matching.peek().is_some() {
                    bail!(
                        "\"{query}\" is only a part of a title, so name the window by its id: {}",
                        Self::name_all(partly_matching)
                    );
                }
                bail!(Self::not_found_message(query, &windows))
            }
            several => bail!(
                "{} windows match \"{query}\", so name one by its id: {}",
                several.len(),
                Self::name_all(several.iter().copied())
            ),
        }
    }

    pub fn is_open(query: &str) -> bool {
        Self::find(query).is_ok()
    }

    pub fn at(point: Point) -> Option<WindowInfo> {
        Self::id_at(point).map(|id| Self::inspect(id.handle(), &mut ProcessInspector::default()))
    }

    pub fn id_at(point: Point) -> Option<WindowId> {
        Self::root_of(unsafe { WindowFromPoint(point.into()) })
    }

    pub fn popup_at(point: Point) -> Option<WindowId> {
        Self::id_at(point).filter(|&id| Self::is_popup(id))
    }

    pub fn root_of(handle: HWND) -> Option<WindowId> {
        let root = unsafe { GetAncestor(handle, GA_ROOT) };
        (!root.is_invalid()).then(|| root.into())
    }

    pub fn layout() -> Vec<WindowPlace> {
        Self::visible_handles()
            .into_iter()
            .filter(|&handle| {
                !Self::lets_clicks_through(handle)
                    && !Self::is_layer_that_closes_panels(handle.into())
            })
            .map(|handle| WindowPlace {
                id: handle.into(),
                area: Self::visible_area(handle),
            })
            .collect()
    }

    pub fn popups_of(window: WindowId) -> Vec<WindowInfo> {
        let mut processes = ProcessInspector::default();
        Self::visible_handles()
            .into_iter()
            .take_while(|&handle| WindowId::from(handle) != window)
            .filter(|&handle| Self::is_popup_of(handle.into(), window))
            .map(|handle| Self::inspect(handle, &mut processes))
            .collect()
    }

    pub fn is_popup(id: WindowId) -> bool {
        let handle = id.handle();
        let (_, extended_style) = Self::styles(handle);
        !Self::has_title_bar(handle)
            && (Self::title(handle).is_empty()
                || extended_style & WS_EX_TOOLWINDOW.0 != 0
                || Self::owner_of(handle).is_some()
                || Self::class_name(handle) == Self::MENU_CLASS)
    }

    pub fn is_popup_of(popup: WindowId, window: WindowId) -> bool {
        let shares_thread = unsafe {
            GetWindowThreadProcessId(popup.handle(), None)
                == GetWindowThreadProcessId(window.handle(), None)
        };
        (shares_thread || Self::is_owned_by(popup, window))
            && !Self::lets_clicks_through(popup.handle())
            && Self::is_popup(popup)
    }

    pub fn is_owned_by(id: WindowId, owner: WindowId) -> bool {
        std::iter::successors(Self::owner_of(id.handle()), |&handle| {
            Self::owner_of(handle)
        })
        .any(|handle| WindowId::from(handle) == owner)
    }

    pub fn is_on_screen(id: WindowId) -> bool {
        let handle = id.handle();
        unsafe { IsWindowVisible(handle) }.as_bool()
            && !unsafe { IsIconic(handle) }.as_bool()
            && !Self::is_cloaked(handle)
    }

    pub fn is_on_another_desktop(handle: HWND) -> bool {
        Self::is_cloaked(handle) && VirtualDesktops::is_on_another_one(handle)
    }

    pub fn is_blocked_by_dialog(id: WindowId) -> bool {
        !unsafe { IsWindowEnabled(id.handle()) }.as_bool()
    }

    pub fn is_covered(window: &WindowInfo) -> bool {
        let process_id = Self::process_id(window.id.handle());
        let is_main_window_beside_it = |other: WindowId| {
            Self::has_taskbar_button(other) && !Self::is_owned_by(other, window.id)
        };
        !Self::is_system_panel(window.id)
            && WindowStack::of_apps_front_to_back()
                .into_iter()
                .take_while(|&handle| WindowId::from(handle) != window.id)
                .filter(|&handle| Self::is_shown(handle) && !Self::lets_clicks_through(handle))
                .filter(|&handle| {
                    Self::process_id(handle) != process_id
                        || is_main_window_beside_it(handle.into())
                })
                .any(|handle| {
                    Self::visible_area(handle)
                        .intersection(window.area)
                        .is_some()
                })
    }

    pub fn system_panels() -> Vec<WindowId> {
        let of_apps = WindowStack::of_apps_front_to_back();
        Self::visible_handles()
            .into_iter()
            .filter(|handle| !of_apps.contains(handle))
            .map(WindowId::from)
            .collect()
    }

    pub fn is_system_panel(id: WindowId) -> bool {
        Self::is_on_screen(id) && !WindowStack::of_apps_front_to_back().contains(&id.handle())
    }

    pub fn is_layer_that_closes_panels(id: WindowId) -> bool {
        Self::class_name(id.handle()) == Self::LAYER_THAT_CLOSES_PANELS_CLASS
    }

    pub fn belong_to_same_process(first: WindowId, second: WindowId) -> bool {
        let owner = Self::process_id(first.handle());
        owner != 0 && owner == Self::process_id(second.handle())
    }

    pub fn visible_area(handle: HWND) -> Area {
        let framed_area = Self::dwm_attribute::<RECT>(handle, DWMWA_EXTENDED_FRAME_BOUNDS)
            .unwrap_or_else(|| Self::outer_rect(handle))
            .into();
        let is_maximized = unsafe { IsZoomed(handle) }.as_bool();
        if is_maximized {
            Monitors::part_shown_when_maximized(handle, framed_area)
        } else {
            framed_area
        }
    }

    pub fn outer_rect(handle: HWND) -> RECT {
        let mut rect = RECT::default();
        unsafe {
            let _ = GetWindowRect(handle, &mut rect);
        }
        rect
    }

    pub fn class_name(handle: HWND) -> String {
        let mut buffer = [0u16; Self::LONGEST_CLASS_NAME];
        let copied = unsafe { GetClassNameW(handle, &mut buffer) }.max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }

    pub fn base_class_name(handle: HWND) -> String {
        let mut buffer = [0u16; Self::LONGEST_CLASS_NAME];
        let copied = unsafe { RealGetWindowClassW(handle, &mut buffer) } as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }

    fn inspect(handle: HWND, processes: &mut ProcessInspector) -> WindowInfo {
        let process_id = Self::process_id(handle);
        let written_title = Self::title(handle);
        let title = if !written_title.is_empty() {
            written_title
        } else if Self::has_title_bar(handle) {
            SpokenTitle::of(handle).unwrap_or_default()
        } else {
            Self::title_of_view_inside(handle)
        };
        WindowInfo {
            id: handle.into(),
            title,
            process_id,
            process: processes.describe(process_id),
            area: Self::visible_area(handle),
            state: Self::state(handle),
            is_active: unsafe { GetForegroundWindow() } == handle,
            is_not_responding: unsafe { IsHungAppWindow(handle) }.as_bool(),
            is_on_another_desktop: Self::is_on_another_desktop(handle),
            keeps_out_of_pictures: Self::keeps_out_of_pictures(handle),
        }
    }

    fn is_worth_naming(handle: HWND) -> bool {
        let has_name =
            !Self::title(handle).is_empty() || !Self::title_of_view_inside(handle).is_empty();
        let is_within_reach = || {
            Self::state(handle) == WindowState::Minimized
                || Self::visible_area(handle)
                    .intersection(Monitors::whole_desktop())
                    .is_some()
        };
        let is_nameless_app_window = || Self::has_title_bar(handle) && is_within_reach();
        !Self::is_desktop(handle) && (has_name || is_nameless_app_window())
    }

    fn title_of_view_inside(frame: HWND) -> String {
        let view_class = HSTRING::from(Self::CORE_WINDOW_CLASS);
        unsafe { FindWindowExW(Some(frame), None, &view_class, PCWSTR::null()) }
            .map(Self::title)
            .unwrap_or_default()
    }

    fn is_on_top_somewhere_in(area: Area, id: WindowId) -> bool {
        area.evenly_spread_points(Self::PROBES_PER_SIDE)
            .any(|point| Self::id_at(point) == Some(id))
    }

    fn keeps_out_of_pictures(handle: HWND) -> bool {
        let mut affinity = WDA_NONE.0;
        let is_known = unsafe { GetWindowDisplayAffinity(handle, &mut affinity) }.is_ok();
        is_known && affinity != WDA_NONE.0
    }

    pub fn process_id(handle: HWND) -> u32 {
        let mut process_id = 0;
        unsafe { GetWindowThreadProcessId(handle, Some(&mut process_id)) };
        process_id
    }

    fn owner_of(handle: HWND) -> Option<HWND> {
        unsafe { GetWindow(handle, GW_OWNER) }
            .ok()
            .filter(|owner| !owner.is_invalid())
    }

    fn styles(handle: HWND) -> (u32, u32) {
        unsafe {
            (
                GetWindowLongPtrW(handle, GWL_STYLE) as u32,
                GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32,
            )
        }
    }

    fn has_title_bar(handle: HWND) -> bool {
        let (style, _) = Self::styles(handle);
        style & WS_CAPTION.0 == WS_CAPTION.0
    }

    fn lets_clicks_through(handle: HWND) -> bool {
        let (_, extended_style) = Self::styles(handle);
        extended_style & WS_EX_TRANSPARENT.0 != 0
    }

    fn state(handle: HWND) -> WindowState {
        unsafe {
            if IsIconic(handle).as_bool() {
                WindowState::Minimized
            } else if IsZoomed(handle).as_bool() {
                WindowState::Maximized
            } else {
                WindowState::Normal
            }
        }
    }

    fn title(handle: HWND) -> String {
        let length = unsafe { GetWindowTextLengthW(handle) }.max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = unsafe { GetWindowTextW(handle, &mut buffer) }.max(0) as usize;
        with_joined_marks(String::from_utf16_lossy(&buffer[..copied]))
    }

    fn is_desktop(handle: HWND) -> bool {
        Self::DESKTOP_CLASSES.contains(&Self::class_name(handle).as_str())
    }

    fn is_cloaked(handle: HWND) -> bool {
        Self::dwm_attribute::<u32>(handle, DWMWA_CLOAKED).is_some_and(|reason| reason != 0)
    }

    fn dwm_attribute<T: Default>(handle: HWND, attribute: DWMWINDOWATTRIBUTE) -> Option<T> {
        let mut value = T::default();
        unsafe {
            DwmGetWindowAttribute(
                handle,
                attribute,
                (&raw mut value).cast(),
                size_of::<T>() as u32,
            )
        }
        .ok()
        .map(|()| value)
    }

    fn visible_handles() -> Vec<HWND> {
        WindowStack::front_to_back()
            .into_iter()
            .filter(|&handle| Self::is_shown(handle))
            .collect()
    }

    fn handles_on_other_desktops() -> Vec<HWND> {
        WindowStack::of_apps_front_to_back()
            .into_iter()
            .filter(|&handle| unsafe { IsWindowVisible(handle) }.as_bool())
            .filter(|&handle| Self::is_on_another_desktop(handle))
            .collect()
    }

    fn is_shown(handle: HWND) -> bool {
        unsafe { IsWindowVisible(handle) }.as_bool()
            && !Self::is_cloaked(handle)
            && !Self::visible_area(handle).is_empty()
    }

    fn not_found_message(query: &str, windows: &[WindowInfo]) -> String {
        format!(
            "no open window matches \"{query}\". Open windows: {}",
            Self::name_all(windows.iter())
        )
    }

    fn name_all<'window>(windows: impl Iterator<Item = &'window WindowInfo>) -> String {
        windows
            .take(Self::SUGGESTION_COUNT)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; ")
    }
}
