use std::time::Instant;

use anyhow::{Result, ensure};

use super::front_window::FrontWindow;
use super::models::{
    ActOutcome, ActRequest, Action, BlockedStep, Focus, NeedsAdministrator, Observe, Step,
};
use super::scene_settler::SceneSettler;
use super::step_runner::StepRunner;
use super::target_resolver::TargetResolver;
use crate::desktop::Desktop;
use crate::input::{Hand, InputTurn, Pacer, UserGuard};
use crate::look::{EarlierPicture, Looker, SceneCapturer, SceneFinder, describe_window};
use crate::report::Report;
use crate::screen::{Detail, KeepAwake};
use crate::view::{Scene, View, ViewBook};
use crate::window::{WindowController, WindowFinder, WindowId, WindowInfo};

pub struct ActSession;

impl ActSession {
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
        desktop.restless_apps.forget_those_that_rested();
        desktop.commands.begin_act();
        desktop
            .input
            .move_like_human(request.human_mouse.unwrap_or_default());
        desktop
            .input
            .type_like_human(request.human_keyboard.unwrap_or_default());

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
        if let Some(window) = window_in_use {
            desktop.restless_places.forget_if_it_rests_in(window);
        }
        let focus = Focus {
            view: requested_view,
            window: window_carried_over.map(WindowFinder::app_window),
            may_close_window: false,
            front: FrontWindow::starting_in(window_in_use, &ids_before),
        };
        let last_step_that_shows = request
            .steps
            .iter()
            .rposition(|step| step.action.can_change_what_app_shows());
        let mut earlier_picture = None;
        let started_at = Instant::now();
        let mut runner = StepRunner::new(desktop, &pacer, focus);
        let mut finished_count = steps_done_before;
        let mut failure = None;
        let mut blocked_step = None;
        for (index, step) in request.steps.iter().enumerate().skip(steps_done_before) {
            if last_step_that_shows == Some(index) {
                earlier_picture =
                    Self::picture_before(index + 1, request, starting_view.as_ref(), active_before);
            }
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
        let has_run_to_the_end = failure.is_none();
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
            agents_window,
            earlier_picture.as_ref(),
            &pacer,
        );
        if has_run_to_the_end && let Err(reason) = pacer.checkpoint() {
            report.add_text(format!("after the last step, {reason:#}"));
        }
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
        agents_window: Option<WindowId>,
        earlier: Option<&EarlierPicture>,
        pacer: &Pacer,
    ) -> Result<Report> {
        if choose() == Observe::None {
            return Ok(Report::default());
        }
        let find_scene = || Self::scene_to_observe(choose(), starting_view, window_user_left());
        let shown_window = |scene: &Scene| scene.window.as_ref().map(|window| window.id);
        let first_scene = find_scene()?;
        let mut warning = SceneSettler::let_app_finish(desktop, &first_scene, agents_window, pacer);
        let mut scene = find_scene()?;
        if shown_window(&scene) != shown_window(&first_scene) {
            warning = SceneSettler::let_app_finish(desktop, &scene, agents_window, pacer);
            scene = find_scene()?;
        }
        let mut report = Report::default();
        if let Some(warning) = warning {
            report.add_text(warning);
        }
        report.append(Looker::picture(desktop, scene, earlier)?);
        Ok(report)
    }

    fn picture_before(
        step_number: usize,
        request: &ActRequest,
        starting_view: Option<&View>,
        active_before: Option<WindowId>,
    ) -> Option<EarlierPicture> {
        let choice = Self::what_to_observe(request, starting_view, active_before, true);
        if choice == Observe::None {
            return None;
        }
        let scene = Self::scene_to_observe(choice, starting_view, None).ok()?;
        let frame = SceneCapturer::capture(&scene).ok()?;
        Some(EarlierPicture { frame, step_number })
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
