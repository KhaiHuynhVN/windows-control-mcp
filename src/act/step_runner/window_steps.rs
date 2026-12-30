use std::time::Duration;

use anyhow::{Context, Result};

use super::StepRunner;
use crate::act::models::{NeedsAdministrator, Step};
use crate::act::target_resolver::TargetResolver;
use crate::geometry::Area;
use crate::window::{
    OpenRequest, OpenedWindow, OpenedWindowFinder, WindowController, WindowFinder, WindowId,
    WindowInfo,
};

impl StepRunner<'_> {
    const WINDOW_INTERVAL: Duration = Duration::from_millis(80);
    const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
    const PATIENCE_FOR_CONTENT: Duration = Duration::from_secs(5);

    pub(super) fn open(&mut self, step: &Step) -> Result<()> {
        let app = Self::required(step.app.as_deref(), "app")?;
        let request = OpenRequest {
            target: app.to_owned(),
            arguments: step.args.clone().unwrap_or_default(),
            folder: step.folder.clone().unwrap_or_default(),
            as_administrator: step.admin.unwrap_or_default(),
        };
        if request.as_administrator && !WindowController::has_administrator_rights() {
            return Err(NeedsAdministrator {
                reason: format!("opening \"{app}\" as administrator needs the user's consent"),
                is_asked_for: true,
            }
            .into());
        }
        let mut finder = OpenedWindowFinder::before_opening();
        finder.expect((self.desktop.opener)(&request)?);
        let timeout = Self::timeout(step);
        let mut opened = None;
        self.pacer.wait_until(timeout, Self::WINDOW_INTERVAL, || {
            opened = finder.find();
            opened.is_some()
        })?;
        match opened.or_else(|| finder.find_splash_screen()) {
            Some(OpenedWindow::New(window)) => {
                let _ = WindowController::activate(window.id);
                let window = self.wait_for_content(window, finder.known_windows())?;
                self.note(format!("opened {window}"));
                self.work_in(&window);
                self.pacer.forget_touch_in_same_app();
                self.focus.may_close_window = true;
            }
            Some(OpenedWindow::OpenBefore(window)) => {
                self.note(format!("{window} was open before and came to the front"));
                self.work_in(&window);
                self.focus.may_close_window = false;
            }
            None => {
                let window_in_front = WindowFinder::active()
                    .map_or_else(|| "no window".to_owned(), |window| window.to_string());
                self.note(format!(
                    "\"{app}\" started but showed no new window within {} ms; {window_in_front} is in front",
                    timeout.as_millis()
                ));
            }
        }
        Ok(())
    }

    pub(super) fn activate(&mut self, step: &Step) -> Result<()> {
        let window = self.window(step)?;
        self.work_in(&window);
        self.focus.may_close_window = true;
        WindowController::activate(window.id)
    }

    pub(super) fn close(&mut self, step: &Step) -> Result<()> {
        let window = self.window_to_close(step.window.as_deref())?;
        Self::ensure_accepts_input(&window)?;
        WindowController::close(window.id)?;
        let is_closed =
            self.pacer
                .wait_until(Self::CLOSE_TIMEOUT, Self::WINDOW_INTERVAL, || {
                    !WindowFinder::is_on_screen(window.id)
                        || WindowFinder::is_blocked_by_dialog(window.id)
                })?
                && !WindowFinder::is_on_screen(window.id);
        if !is_closed {
            self.note(format!(
                "{window} is still open, it may be asking about unsaved work"
            ));
            self.work_in(&window);
            let _ = WindowController::activate(window.id);
        } else if self
            .focus
            .window
            .is_some_and(|focused| focused.id == window.id)
        {
            self.focus.window = None;
        }
        Ok(())
    }

    pub(super) fn place(&self, step: &Step) -> Result<()> {
        let [left, top, width, height] = *Self::required(step.rect.as_ref(), "rect")?;
        WindowController::place(
            self.window_within_reach(step)?.id,
            Area::new(left, top, width, height),
        )
    }

    pub(super) fn window_within_reach(&self, step: &Step) -> Result<WindowInfo> {
        let window = self.window(step)?;
        Self::ensure_accepts_input(&window)?;
        Ok(window)
    }

    fn window(&self, step: &Step) -> Result<WindowInfo> {
        TargetResolver::window(self.desktop, self.focus, step.window.as_deref())
    }

    fn window_to_close(&self, requested: Option<&str>) -> Result<WindowInfo> {
        if let Some(query) = requested {
            if query.eq_ignore_ascii_case(WindowFinder::ACTIVE) {
                self.ensure_expected_window_is_in_front()?;
            }
            return WindowFinder::find_without_guessing(query);
        }
        self.focus
            .window
            .filter(|_| self.focus.may_close_window)
            .and_then(|window| WindowFinder::describe(window.id).ok())
            .context(
                "name the window to close, for example window=\"w123\"; only a window that this call opened or activated is closed by default",
            )
    }

    fn work_in(&mut self, window: &WindowInfo) {
        self.focus.window = Some(window.into());
        self.focus.front.work_in(window.id);
    }

    fn wait_for_content(
        &self,
        opened: WindowInfo,
        known_windows: &[WindowId],
    ) -> Result<WindowInfo> {
        if !WindowController::accepts_input(&opened) {
            return Ok(opened);
        }
        let reader = &self.desktop.element_reader;
        let mut current = opened;
        self.pacer
            .wait_until(Self::PATIENCE_FOR_CONTENT, Self::WINDOW_INTERVAL, || {
                let shown = WindowFinder::window_or_successor((&current).into(), known_windows);
                if let Some(window) = shown {
                    if window.id != current.id {
                        let _ = WindowController::activate(window.id);
                    }
                    current = window;
                }
                reader.has_controls(current.id.handle())
            })?;
        Ok(current)
    }
}
