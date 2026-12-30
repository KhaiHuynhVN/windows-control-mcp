use std::time::{Duration, Instant};

use super::models::{OpenedWindow, StartedApp, WindowId, WindowInfo};
use super::process_inspector::ProcessInspector;
use super::window_finder::WindowFinder;
use crate::input::UserGuard;

pub struct OpenedWindowFinder {
    known_windows: Vec<WindowId>,
    active_before: Option<WindowInfo>,
    app: StartedApp,
    opened_at: Instant,
    opened_at_file_time: u64,
}

impl OpenedWindowFinder {
    const PATIENCE_FOR_WINDOW_OF_APP: Duration = Duration::from_millis(1500);
    const PATIENCE_FOR_NEW_WINDOW: Duration = Duration::from_secs(1);
    const HOST_OF_STORE_APPS: &'static str = "ApplicationFrameHost.exe";

    pub fn before_opening() -> Self {
        Self {
            known_windows: WindowFinder::visible_ids(),
            active_before: WindowFinder::active(),
            app: StartedApp::default(),
            opened_at: Instant::now(),
            opened_at_file_time: ProcessInspector::file_time_now(),
        }
    }

    pub fn expect(&mut self, app: StartedApp) {
        self.app = app;
    }

    pub fn known_windows(&self) -> &[WindowId] {
        &self.known_windows
    }

    pub fn find(&self) -> Option<OpenedWindow> {
        self.best_of(self.new_windows(true))
            .map(OpenedWindow::New)
            .or_else(|| self.window_brought_to_front().map(OpenedWindow::OpenBefore))
    }

    pub fn find_splash_screen(&self) -> Option<OpenedWindow> {
        self.best_of(self.new_windows(false)).map(OpenedWindow::New)
    }

    fn new_windows(&self, are_main_windows: bool) -> Vec<WindowInfo> {
        WindowFinder::list()
            .into_iter()
            .filter(|window| {
                !self.known_windows.contains(&window.id)
                    && WindowFinder::has_taskbar_button(window.id) == are_main_windows
                    && !WindowFinder::is_system_panel(window.id)
            })
            .collect()
    }

    fn best_of(&self, new_windows: Vec<WindowInfo>) -> Option<WindowInfo> {
        let is_patience_over = self.opened_at.elapsed() >= Self::PATIENCE_FOR_WINDOW_OF_APP;
        let position = new_windows
            .iter()
            .position(|window| self.comes_from_app(window))
            .or(is_patience_over.then_some(0))?;
        new_windows.into_iter().nth(position)
    }

    fn comes_from_app(&self, window: &WindowInfo) -> bool {
        Self::is_store_app(window)
            || self.is_program_of(window)
            || ProcessInspector::start_time(window.process_id)
                .is_some_and(|started_at| started_at >= self.opened_at_file_time)
    }

    fn is_program_of(&self, window: &WindowInfo) -> bool {
        self.app.program_name.as_ref().map_or_else(
            || Self::is_store_app(window),
            |program| window.process.name.eq_ignore_ascii_case(program),
        )
    }

    fn is_store_app(window: &WindowInfo) -> bool {
        window.process.name == Self::HOST_OF_STORE_APPS
    }

    fn window_brought_to_front(&self) -> Option<WindowInfo> {
        let active = WindowFinder::active()?;
        let before = self.active_before.as_ref()?;
        let elapsed = self.opened_at.elapsed();
        let is_change_made_by_app = if active.id == before.id {
            active.title != before.title && elapsed >= Self::PATIENCE_FOR_NEW_WINDOW
        } else {
            WindowFinder::is_on_screen(before.id) && !UserGuard::has_user_acted_within(elapsed)
        };
        (self.known_windows.contains(&active.id)
            && is_change_made_by_app
            && self.is_program_of(&active))
        .then_some(active)
    }
}
