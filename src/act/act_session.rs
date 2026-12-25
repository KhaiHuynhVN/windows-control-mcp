use std::time::{Duration, Instant};

use anyhow::{Result, ensure};

use super::front_window::FrontWindow;
use super::models::{
    ActOutcome, ActRequest, Action, BlockedStep, Focus, NeedsAdministrator, Observe, Step,
};
use super::step_runner::StepRunner;
use super::target_resolver::TargetResolver;
use crate::desktop::Desktop;
use crate::input::{Hand, InputTurn, Pacer, UserGuard};
use crate::look::{Looker, SceneCapturer, SceneFinder, describe_window};
use crate::report::Report;
use crate::screen::{Detail, KeepAwake, StabilityWatcher};
use crate::view::{Scene, View, ViewBook};
use crate::window::{WindowController, WindowFinder, WindowId, WindowInfo};

pub struct ActSession;

impl ActSession {
    const SETTLE_QUIET: Duration = Duration::from_millis(150);
    const SETTLE_TIMEOUT: Duration = Duration::from_millis(1200);

    pub fn run(
        desktop: &mut Desktop,
        request: &ActRequest,
        steps_done_before: usize,
        is_cancelled: impl Fn() -> bool + Send + 'static,
    ) -> Result<ActOutcome> {
        ensure!(!request.steps.is_empty(), "steps is empty");
        let _awake = KeepAwake::begin();
        let _watch = UserGuard::begin_act()?;
        let pacer = Pacer::new(is_cancelled);
        pacer.checkpoint()?;

        let requested_view = request.view.as_deref();
        let starting_view = desktop.views.find(requested_view).cloned();
        let window_carried_over = (steps_done_before > 0)
            .then(|| desktop.views.window_in_use(None))
            .flatten();
        let first_disturbing_step = request
            .steps
            .iter()
            .skip(steps_done_before)
            .find(|step| step.action.disturbs_user());
        let _turn = first_disturbing_step
            .map(|_| InputTurn::take(&pacer))
            .transpose()?;
        if let Some(step) = first_disturbing_step {
            pacer.give_way(Hand::Mouse)?;
            desktop.input.forget_pointer();
            window_carried_over
                .or_else(|| Self::expected_window(&desktop.views, requested_view, step))
                .filter(|&window| WindowFinder::describe(window).is_ok())
                .map_or(Ok(()), WindowController::activate)?;
        }

        let windows_before = WindowFinder::list();
        let ids_before = WindowFinder::visible_ids();
        let active_before = WindowFinder::active_id();
        let window_in_use = window_carried_over
            .or_else(|| desktop.views.window_in_use(requested_view))
            .or_else(|| active_before.filter(|_| requested_view.is_some()));
        let focus = Focus {
            view: requested_view,
            window: window_carried_over.map(WindowFinder::app_window),
            may_close_window: false,
            front: FrontWindow::starting_in(window_in_use, &ids_before),
        };
        let started_at = Instant::now();
        let mut runner = StepRunner::new(desktop, &pacer, focus);
        let mut finished_count = steps_done_before;
        let mut failure = None;
        let mut blocked_step = None;
        for (index, step) in request.steps.iter().enumerate().skip(steps_done_before) {
            let Err(error) = runner.run(index + 1, step) else {
                finished_count += 1;
                continue;
            };
            if let Some(need) = error.downcast_ref::<NeedsAdministrator>() {
                blocked_step = Some(BlockedStep {
                    finished_steps: index,
                    reason: need.reason.clone(),
                    is_asked_for: need.is_asked_for,
                });
                break;
            }
            if step.optional == Some(true) && pacer.checkpoint().is_ok() {
                runner.note(format!("failed but optional: {error:#}"));
                continue;
            }
            failure = Some(format!(
                "STOPPED at step {} ({:?}): {error:#}",
                index + 1,
                step.action
            ));
            break;
        }
        let step_report = runner.finish();
        let must_let_go = failure.is_some() || blocked_step.is_some();
        if must_let_go || !request.keep_held.unwrap_or_default() {
            desktop.input.release_everything();
        }
        if blocked_step.is_some() {
            return Ok(ActOutcome {
                report: step_report,
                blocked_step,
            });
        }

        let mut report = Report::default();
        report.add_text(format!(
            "{finished_count} of {} steps done in {:.1}s",
            request.steps.len(),
            started_at.elapsed().as_secs_f64()
        ));
        if let Some(failure) = failure {
            report.add_text(failure);
        }
        if let Some(note) = pacer.describe_user() {
            report.add_text(note);
        }
        if desktop.input.is_holding_anything() {
            report.add_text("some keys or buttons are still held");
        }
        report.append(step_report);
        let agents_window = desktop.views.window_used_since_last_view();
        let window_user_left = || agents_window.filter(|_| pacer.has_user_left());
        let choose = || {
            let is_front_window_agents = window_user_left().is_none();
            Self::what_to_observe(
                request,
                starting_view.as_ref(),
                active_before,
                is_front_window_agents,
            )
        };
        let observation = Self::observe(
            desktop,
            choose,
            starting_view.as_ref(),
            window_user_left,
            &pacer,
        );
        if let Some(window) = window_user_left() {
            desktop.views.note_window_in_use(Some(window));
        }
        if let Some(changes) = Self::describe_window_changes(&windows_before, &WindowFinder::list())
        {
            report.add_text(changes);
        }
        match observation {
            Ok(picture) => report.append(picture),
            Err(error) => report.add_text(format!("no image: {error:#}")),
        }
        Ok(ActOutcome {
            report,
            blocked_step: None,
        })
    }

    fn expected_window(
        views: &ViewBook,
        requested_view: Option<&str>,
        first_step: &Step,
    ) -> Option<WindowId> {
        if !first_step.action.uses_mouse_or_keyboard() {
            return None;
        }
        let points_into_view = first_step.path.is_some()
            || first_step.at.as_ref().is_some_and(TargetResolver::is_point);
        if points_into_view {
            return Some(views.find(requested_view)?.scene.window.as_ref()?.id);
        }
        let types_where_focus_is = matches!(
            first_step.action,
            Action::Type | Action::Key | Action::KeyDown
        ) && first_step.at.is_none();
        views.named_window(requested_view).or_else(|| {
            views
                .window_in_use(requested_view)
                .filter(|_| types_where_focus_is)
        })
    }

    fn what_to_observe(
        request: &ActRequest,
        starting_view: Option<&View>,
        active_before: Option<WindowId>,
        is_front_window_agents: bool,
    ) -> Observe {
        let requested = request.observe.unwrap_or_default();
        let window_that_came_to_front = WindowFinder::active()
            .map(|window| window.id)
            .filter(|&id| is_front_window_agents && Some(id) != active_before);
        let is_view_replaced = starting_view
            .and_then(|view| view.scene.window.as_ref())
            .is_some_and(|window| {
                window_that_came_to_front.is_some_and(|front| front != window.id)
            });
        if requested == Observe::View && is_view_replaced {
            Observe::Active
        } else {
            requested
        }
    }

    fn observe(
        desktop: &mut Desktop,
        choose: impl Fn() -> Observe,
        starting_view: Option<&View>,
        window_user_left: impl Fn() -> Option<WindowId>,
        pacer: &Pacer,
    ) -> Result<Report> {
        let find_scene =
            |choice: Observe| Self::scene_to_observe(choice, starting_view, window_user_left());
        let first_choice = choose();
        if first_choice == Observe::None {
            return Ok(Report::default());
        }
        Self::settle(&find_scene(first_choice)?, pacer);
        let final_choice = choose();
        if final_choice != first_choice {
            Self::settle(&find_scene(final_choice)?, pacer);
        }
        let scene = find_scene(final_choice)?;
        let mut report = Report::default();
        if SceneCapturer::is_app_busy(&scene) {
            report.add_text(
                "the app is still busy, so this image may show an earlier state; look again before acting",
            );
        }
        report.append(Looker::picture(desktop, scene)?);
        Ok(report)
    }

    fn scene_to_observe(
        observe: Observe,
        starting_view: Option<&View>,
        window_user_left: Option<WindowId>,
    ) -> Result<Scene> {
        let detail = starting_view.map_or(Detail::Normal, |view| view.scene.detail);
        match (observe, starting_view) {
            (Observe::View, Some(view)) => SceneFinder::same_as(view),
            (Observe::Active, _) => window_user_left
                .and_then(|window| WindowFinder::describe(window).ok())
                .map_or_else(
                    || SceneFinder::active_window(detail),
                    |window| Ok(SceneFinder::of_window(window, detail)),
                ),
            _ => SceneFinder::active_monitor(detail),
        }
    }

    fn settle(scene: &Scene, pacer: &Pacer) {
        let _ = StabilityWatcher::wait(
            || SceneCapturer::capture(scene),
            || SceneCapturer::is_app_busy(scene),
            Self::SETTLE_QUIET,
            Self::SETTLE_TIMEOUT,
            pacer,
        );
    }

    fn describe_window_changes(before: &[WindowInfo], after: &[WindowInfo]) -> Option<String> {
        let opened = after
            .iter()
            .filter(|window| !before.iter().any(|known| known.id == window.id))
            .map(|window| format!("window opened: {}", describe_window(window)));
        let closed = before
            .iter()
            .filter(|window| !after.iter().any(|known| known.id == window.id))
            .map(|window| format!("window closed: {window}"));
        let changes: Vec<String> = opened.chain(closed).collect();
        (!changes.is_empty()).then(|| changes.join("\n"))
    }
}
