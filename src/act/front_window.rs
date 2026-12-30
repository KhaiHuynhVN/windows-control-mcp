use super::models::ExpectedFront;
use crate::window::{AppWindow, WindowFinder, WindowId, WindowInfo};

#[derive(Clone, Copy, Debug, Default)]
pub struct FrontWindow<'session> {
    windows_before: &'session [WindowId],
    expected: ExpectedFront,
}

impl<'session> FrontWindow<'session> {
    pub fn starting_in(window: Option<WindowId>, windows_before: &'session [WindowId]) -> Self {
        let mut front = Self {
            windows_before,
            expected: ExpectedFront::NothingYet,
        };
        if let Some(window) = window {
            front.work_in(window);
        }
        front
    }

    pub const fn windows_before(&self) -> &'session [WindowId] {
        self.windows_before
    }

    pub const fn is_nothing_known_yet(&self) -> bool {
        matches!(self.expected, ExpectedFront::NothingYet)
    }

    pub const fn working_window(&self) -> Option<WindowId> {
        match self.expected {
            ExpectedFront::Window { window, .. } => Some(window.id),
            ExpectedFront::Anything | ExpectedFront::NothingYet => None,
        }
    }

    pub fn work_in(&mut self, window: WindowId) {
        self.expected = ExpectedFront::Window {
            window: WindowFinder::app_window(window),
            is_main: WindowFinder::has_taskbar_button(window),
        };
    }

    pub const fn work_in_whatever_comes(&mut self) {
        self.expected = ExpectedFront::Anything;
    }

    pub fn press_in(&mut self, pressed: WindowId) {
        let is_panel_beside_front =
            WindowFinder::active_id() != Some(pressed) && WindowFinder::is_system_panel(pressed);
        if is_panel_beside_front {
            self.work_in_whatever_comes();
            return;
        }
        if !WindowFinder::is_popup(pressed) {
            self.work_in(pressed);
            return;
        }
        let is_own_popup = self
            .working_window()
            .is_some_and(|working| WindowFinder::is_popup_of(pressed, working));
        if !is_own_popup {
            self.work_in_whatever_comes();
        }
    }

    pub fn follow(&mut self, windows_named: &[WindowId]) {
        if let Some(front) = WindowFinder::active_id()
            && !WindowFinder::is_popup(front)
            && self.is_expected(WindowFinder::app_window(front), windows_named)
        {
            self.work_in(front);
        }
    }

    pub fn unexpected(&self, windows_named: &[WindowId]) -> Option<WindowInfo> {
        WindowFinder::active_id()
            .filter(|&front| !self.is_expected(WindowFinder::app_window(front), windows_named))
            .and_then(|front| WindowFinder::describe(front).ok())
    }

    fn is_expected(&self, front: AppWindow, windows_named: &[WindowId]) -> bool {
        match self.expected {
            ExpectedFront::Anything => true,
            ExpectedFront::NothingYet => windows_named.contains(&front.id),
            ExpectedFront::Window { window, is_main } => {
                let has_opened_since = !self.windows_before.contains(&front.id);
                let is_same_app_after_side_window =
                    !is_main && window.process_id == front.process_id;
                window.id == front.id
                    || has_opened_since
                    || is_same_app_after_side_window
                    || windows_named.contains(&front.id)
                    || WindowFinder::is_on_screen(window.id)
            }
        }
    }
}
