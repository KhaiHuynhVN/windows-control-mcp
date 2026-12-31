mod aiming;
mod control_steps;
mod keyboard_steps;
mod mouse_steps;
mod picture_steps;
mod typing_steps;
mod window_steps;

use std::borrow::Cow;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};

use super::condition_checker::ConditionChecker;
use super::models::{Action, Condition, Focus, NeedsAdministrator, Step};
use super::scene_settler::SceneSettler;
use super::target_resolver::TargetResolver;
use crate::desktop::Desktop;
use crate::element::ElementActor;
use crate::input::{Hand, Pacer};
use crate::report::Report;
use crate::view::Scene;
use crate::window::{WindowController, WindowFinder, WindowInfo};

pub struct StepRunner<'session> {
    desktop: &'session mut Desktop,
    pacer: &'session Pacer,
    focus: Focus<'session>,
    step_number: usize,
    has_acted: bool,
    report: Report,
}

impl<'session> StepRunner<'session> {
    const DEFAULT_TIMEOUT_MS: u64 = 10_000;
    const DEFAULT_QUIET_MS: u64 = 400;
    const DEFAULT_REPEATS_UNTIL: u32 = 20;
    const CONDITION_INTERVAL: Duration = Duration::from_millis(150);
    const BUSY_CHECK_INTERVAL: Duration = Duration::from_millis(15);
    const PATIENCE_FOR_NEXT_WINDOW: Duration = Duration::from_millis(2500);
    const NEXT_WINDOW_INTERVAL: Duration = Duration::from_millis(50);

    pub fn new(
        desktop: &'session mut Desktop,
        pacer: &'session Pacer,
        focus: Focus<'session>,
    ) -> Self {
        Self {
            desktop,
            pacer,
            focus,
            step_number: 0,
            has_acted: false,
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
        let repetition = Self::repetition_of(step);
        let step_at = |turn: u32| if turn == 0 { step } else { &*repetition };
        let Some(until) = &step.until else {
            return (0..step.times.unwrap_or(1)).try_for_each(|turn| self.perform(step_at(turn)));
        };
        ConditionChecker::ensure_complete(until)?;
        let repeats = step.times.unwrap_or(Self::DEFAULT_REPEATS_UNTIL);
        for turn in 0..repeats {
            if self.holds(until) {
                return Ok(());
            }
            self.perform(step_at(turn))?;
            self.pacer.pause(Self::CONDITION_INTERVAL)?;
        }
        ensure!(
            self.holds(until),
            "the until condition still does not hold after {repeats} times"
        );
        Ok(())
    }

    fn repetition_of(step: &Step) -> Cow<'_, Step> {
        let does_target_move_away = step.action == Action::Scroll;
        if does_target_move_away {
            Cow::Owned(Step {
                at: None,
                ..step.clone()
            })
        } else {
            Cow::Borrowed(step)
        }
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
        if step.action.can_change_what_app_shows() {
            self.wait_while_app_is_busy(step.action, Self::timeout(step))?;
        }
        if step.action.changes_window_in_front() {
            self.pacer.give_way(Hand::Keyboard)?;
        }
        self.carry_out(step)?;
        self.has_acted |=
            step.action.can_change_what_app_shows() || step.action.changes_window_in_front();
        Ok(())
    }

    fn carry_out(&mut self, step: &Step) -> Result<()> {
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
            Action::SetValue => self.set_value(step),
            Action::Toggle => self.toggle(step),
            Action::Expand => self.expand(step),
            Action::Collapse => self.collapse(step),
            Action::Select => self.select(step),
            Action::Reveal => self.reveal(step),
            Action::Focus => self.move_focus(step),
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
            Action::Copy => self.copy(step),
            Action::Look => self.take_picture(step),
            Action::Elevate => self.elevate(),
        }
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

    fn wait_while_app_is_busy(&self, action: Action, timeout: Duration) -> Result<()> {
        let mut busy_window = None;
        self.pacer
            .wait_until(timeout, Self::BUSY_CHECK_INTERVAL, || {
                busy_window = self
                    .windows_that_take(action)
                    .into_iter()
                    .find(|window| WindowController::is_busy(window.id));
                busy_window.is_none()
            })?;
        busy_window.map_or(Ok(()), |window| {
            Err(anyhow!(
                "{window} has been busy for {} ms, so nothing more was sent; look again later",
                timeout.as_millis()
            ))
        })
    }

    fn windows_that_take(&self, action: Action) -> Vec<WindowInfo> {
        if action.uses_mouse_or_keyboard() {
            WindowFinder::active().into_iter().collect()
        } else {
            TargetResolver::windows_to_search(self.desktop, self.focus)
        }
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
        let remark = SceneSettler::wait_until_stable(
            self.desktop,
            find_scene,
            focus.front.working_window(),
            Duration::from_millis(step.quiet_ms.unwrap_or(Self::DEFAULT_QUIET_MS)),
            Self::timeout(step),
            self.pacer,
        )?;
        if let Some(remark) = remark {
            self.note(remark);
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
