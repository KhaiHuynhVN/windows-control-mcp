mod aiming;
mod keyboard_steps;
mod mouse_steps;
mod window_steps;

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use super::condition_checker::ConditionChecker;
use super::models::{Action, Condition, Focus, NeedsAdministrator, Step};
use super::scene_settler::SceneSettler;
use super::target_resolver::TargetResolver;
use crate::clipboard::Clipboard;
use crate::desktop::Desktop;
use crate::element::{ElementActor, UiElement};
use crate::input::{Hand, Pacer};
use crate::look::{LookRequest, Looker, SceneFinder};
use crate::report::Report;
use crate::screen::Stability;
use crate::view::Scene;
use crate::window::{WindowController, WindowFinder, WindowInfo};

pub struct StepRunner<'session> {
    desktop: &'session mut Desktop,
    pacer: &'session Pacer,
    focus: Focus<'session>,
    last_press_at: Option<Instant>,
    step_number: usize,
    report: Report,
}

impl<'session> StepRunner<'session> {
    const DEFAULT_TIMEOUT_MS: u64 = 10_000;
    const DEFAULT_QUIET_MS: u64 = 400;
    const DEFAULT_REPEATS_UNTIL: u32 = 20;
    const CONDITION_INTERVAL: Duration = Duration::from_millis(150);
    const BUSY_CHECK_INTERVAL: Duration = Duration::from_millis(15);
    const PATIENCE_FOR_NEXT_WINDOW: Duration = Duration::from_secs(1);
    const NEXT_WINDOW_INTERVAL: Duration = Duration::from_millis(50);
    const PATIENCE_FOR_VALUE: Duration = Duration::from_millis(500);
    const VALUE_INTERVAL: Duration = Duration::from_millis(30);
    const PATIENCE_FOR_FOCUS: Duration = Duration::from_millis(500);
    const FOCUS_CHECK_INTERVAL: Duration = Duration::from_millis(30);

    pub fn new(
        desktop: &'session mut Desktop,
        pacer: &'session Pacer,
        focus: Focus<'session>,
    ) -> Self {
        Self {
            desktop,
            pacer,
            focus,
            last_press_at: None,
            step_number: 0,
            report: Report::default(),
        }
    }

    pub fn run(&mut self, step_number: usize, step: &Step) -> Result<()> {
        self.step_number = step_number;
        if let Some(condition) = &step.when {
            ConditionChecker::ensure_complete(condition)?;
            if !self.holds(condition) {
                self.note("skipped, its when condition does not hold");
                return Ok(());
            }
        }
        if step.action == Action::WaitFor {
            return self.wait_for(step);
        }
        let Some(until) = &step.until else {
            return (0..step.times.unwrap_or(1)).try_for_each(|_| self.perform(step));
        };
        ConditionChecker::ensure_complete(until)?;
        let repeats = step.times.unwrap_or(Self::DEFAULT_REPEATS_UNTIL);
        for _ in 0..repeats {
            if self.holds(until) {
                return Ok(());
            }
            self.perform(step)?;
            self.pacer.pause(Self::CONDITION_INTERVAL)?;
        }
        ensure!(
            self.holds(until),
            "the until condition still does not hold after {repeats} times"
        );
        Ok(())
    }

    pub fn note(&mut self, text: impl AsRef<str>) {
        self.report
            .add_text(format!("step {}: {}", self.step_number, text.as_ref()));
    }

    pub fn finish(mut self) -> Report {
        self.follow_front_window();
        self.desktop
            .views
            .note_window_in_use(self.focus.front.working_window());
        self.report
    }

    fn perform(&mut self, step: &Step) -> Result<()> {
        self.pacer.checkpoint()?;
        self.follow_front_window();
        if step.action.uses_mouse_or_keyboard() {
            self.wait_while_app_is_busy(Self::timeout(step))?;
        }
        if step.action.changes_window_in_front() {
            self.pacer.give_way(Hand::Keyboard)?;
        }
        match step.action {
            Action::Move => self.move_pointer(step),
            Action::Click => self.click(step),
            Action::MouseDown => self.hold_button(step),
            Action::MouseUp => self.let_go_of_button(step),
            Action::Drag => self.drag(step),
            Action::Scroll => self.scroll(step),
            Action::Type => self.type_text(step),
            Action::Key => self.press_keys(step),
            Action::KeyDown => self.hold_keys(step),
            Action::KeyUp => self.let_go_of_keys(step),
            Action::Wait => {
                let duration = *Self::required(step.ms.as_ref(), "ms")?;
                self.pacer.pause(Duration::from_millis(duration))
            }
            Action::WaitStable => self.wait_until_stable(step),
            Action::WaitFor => self.wait_for(step),
            Action::Invoke => {
                let element = self.element(step)?;
                self.wait_if_early_presses_are_ignored(&element)?;
                ElementActor::invoke(&element)
            }
            Action::SetValue => {
                let value = Self::required(step.value.as_deref(), "value")?;
                let element = self.element(step)?;
                ElementActor::set_value(&element, value)?;
                self.compare_with_wanted_value(&element, value)
            }
            Action::Toggle => ElementActor::toggle(&self.element(step)?),
            Action::Expand => ElementActor::expand(&self.element(step)?),
            Action::Collapse => ElementActor::collapse(&self.element(step)?),
            Action::Select => ElementActor::select(&self.element(step)?),
            Action::Reveal => ElementActor::reveal(&self.element(step)?),
            Action::Focus => {
                let element = self.element(step)?;
                ElementActor::focus(&element)?;
                self.pacer.forget_touch_in_same_app();
                self.compare_with_wanted_focus(&element)
            }
            Action::Open => self.open(step),
            Action::Activate => self.activate(step),
            Action::Close => self.close(step),
            Action::Minimize => {
                WindowController::minimize(self.window_within_reach(step)?.id);
                Ok(())
            }
            Action::Maximize => {
                WindowController::maximize(self.window_within_reach(step)?.id);
                Ok(())
            }
            Action::Restore => {
                WindowController::restore(self.window_within_reach(step)?.id);
                Ok(())
            }
            Action::Place => self.place(step),
            Action::Copy => Clipboard::write_text(Self::required(step.text.as_deref(), "text")?),
            Action::Look => self.take_picture(step),
            Action::Elevate => self.elevate(),
        }
    }

    fn compare_with_wanted_value(&mut self, element: &UiElement, wanted: &str) -> Result<()> {
        let mut other_value = None;
        self.pacer
            .wait_until(Self::PATIENCE_FOR_VALUE, Self::VALUE_INTERVAL, || {
                other_value = ElementActor::value_other_than(element, wanted);
                other_value.is_none()
            })?;
        if let Some(value) = other_value {
            self.note(format!("the control shows \"{value}\" after that"));
        }
        Ok(())
    }

    fn compare_with_wanted_focus(&mut self, element: &UiElement) -> Result<()> {
        let reader = &self.desktop.element_reader;
        let has_focus =
            self.pacer
                .wait_until(Self::PATIENCE_FOR_FOCUS, Self::FOCUS_CHECK_INTERVAL, || {
                    reader.has_focus_within(element)
                })?;
        if !has_focus {
            let holder = reader
                .focused_control()
                .map_or_else(|| "nothing".to_owned(), |control| control.to_string());
            self.note(format!(
                "the element did not take the keyboard focus, {holder} has it; click the field instead"
            ));
        }
        Ok(())
    }

    fn follow_front_window(&mut self) {
        if self.pacer.has_user_left() {
            return;
        }
        let named_windows = TargetResolver::ids_of_named_windows(self.desktop, self.focus);
        self.focus.front.follow(&named_windows);
    }

    fn ensure_expected_window_is_in_front(&self) -> Result<()> {
        let unexpected = || TargetResolver::unexpected_window_in_front(self.desktop, self.focus);
        self.pacer.wait_until(
            Self::PATIENCE_FOR_NEXT_WINDOW,
            Self::NEXT_WINDOW_INTERVAL,
            || unexpected().is_none(),
        )?;
        let Some(stranger) = unexpected() else {
            return Ok(());
        };
        ensure!(
            !self.focus.front.is_nothing_known_yet(),
            "no window has been looked at, opened or activated yet, so nothing was sent to {stranger}, which is in front; look first, or begin with open or activate"
        );
        bail!(
            "the window this call worked in has closed and {stranger} is in front now, so nothing was sent to it; activate the window you mean, or look again"
        )
    }

    fn wait_while_app_is_busy(&self, timeout: Duration) -> Result<()> {
        let is_free = self
            .pacer
            .wait_until(timeout, Self::BUSY_CHECK_INTERVAL, || {
                !WindowFinder::active_id().is_some_and(WindowController::is_busy)
            })?;
        ensure!(
            is_free,
            "{} has been busy for {} ms, so nothing more was sent; look again later",
            WindowFinder::active().map_or_else(|| "the app".to_owned(), |app| app.to_string()),
            timeout.as_millis()
        );
        Ok(())
    }

    fn wait_until_stable(&mut self, step: &Step) -> Result<()> {
        let focus = self.focus;
        let find_scene = |desktop: &Desktop| {
            let Some(region) = step.region else {
                return TargetResolver::scene_in_focus(desktop, focus);
            };
            let view = desktop.views.resolve(focus.view)?;
            Ok(Scene {
                area: view.area_on_screen(region),
                is_whole_window: false,
                ..view.scene
            })
        };
        let timeout = Self::timeout(step);
        let stability = SceneSettler::wait_until_stable(
            self.desktop,
            find_scene,
            focus.front.working_window(),
            Duration::from_millis(step.quiet_ms.unwrap_or(Self::DEFAULT_QUIET_MS)),
            timeout,
            self.pacer,
        )?;
        match stability {
            Stability::Stable => {}
            Stability::StillWorking => {
                self.note("nothing moves any more, but the app is still busy");
            }
            Stability::StillChanging => {
                self.note(format!("still changing after {} ms", timeout.as_millis()));
            }
        }
        Ok(())
    }

    fn wait_for(&mut self, step: &Step) -> Result<()> {
        let condition = step
            .until
            .as_ref()
            .context("wait_for needs until, for example until={\"window\":\"Save As\"}")?;
        ConditionChecker::ensure_complete(condition)?;
        self.follow_front_window();
        let timeout = Self::timeout(step);
        let (pacer, focus) = (self.pacer, self.focus);
        let is_met = pacer.wait_until(timeout, Self::CONDITION_INTERVAL, || {
            ConditionChecker::holds(self.desktop, focus, condition)
        })?;
        ensure!(is_met, "timed out after {} ms", timeout.as_millis());
        Ok(())
    }

    fn take_picture(&mut self, step: &Step) -> Result<()> {
        let request = LookRequest {
            target: step.window.clone(),
            region: step.region,
            view: self.focus.view.map(ToOwned::to_owned),
            ..LookRequest::default()
        };
        let is_specific = request.target.is_some() || request.region.is_some();
        let scene = if is_specific {
            SceneFinder::find(self.desktop, &request)?
        } else {
            TargetResolver::scene_in_focus(self.desktop, self.focus)?
        };
        let warning = SceneSettler::let_app_finish(
            self.desktop,
            &scene,
            self.focus.front.working_window(),
            self.pacer,
        );
        let picture = Looker::picture(self.desktop, scene, None)?;
        self.note("picture");
        if let Some(warning) = warning {
            self.note(warning);
        }
        self.report.append(picture);
        Ok(())
    }

    fn elevate(&mut self) -> Result<()> {
        if !WindowController::has_administrator_rights() {
            return Err(NeedsAdministrator {
                reason: "administrator rights need the user's consent".to_owned(),
                is_asked_for: true,
            }
            .into());
        }
        self.note("administrator rights are on");
        Ok(())
    }

    fn holds(&mut self, condition: &Condition) -> bool {
        ConditionChecker::holds(self.desktop, self.focus, condition)
    }

    fn timeout(step: &Step) -> Duration {
        Duration::from_millis(step.timeout_ms.unwrap_or(Self::DEFAULT_TIMEOUT_MS))
    }

    fn required<'step, T: ?Sized>(value: Option<&'step T>, name: &str) -> Result<&'step T> {
        value.with_context(|| format!("\"{name}\" is missing"))
    }

    fn ensure_accepts_input(window: &WindowInfo) -> Result<()> {
        if WindowController::accepts_input(window) {
            return Ok(());
        }
        Err(NeedsAdministrator {
            reason: format!("{window} runs as administrator, so Windows ignores input from here"),
            is_asked_for: false,
        }
        .into())
    }
}
