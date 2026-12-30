use std::time::Duration;

use anyhow::Result;

use super::app_at_work::AppAtWork;
use crate::desktop::Desktop;
use crate::input::Pacer;
use crate::look::SceneCapturer;
use crate::screen::{Patience, Stability, StabilityWatcher};
use crate::view::Scene;
use crate::window::{WindowId, WorkMeter};

pub struct SceneSettler;

impl SceneSettler {
    const APP_IS_STILL_BUSY: &str =
        "the app is still busy, so this image may show an earlier state; look again before acting";
    const APP_IS_STILL_LOADING: &str = "something small keeps turning in this picture, so the app may still be loading; wait_stable waits until it stops";
    const PICTURE_STILL_MOVES: &str =
        "something in this picture was still moving when it was taken";
    const QUIET: Duration = Duration::from_millis(150);
    const LONGEST_CHANGE: Duration = Duration::from_millis(1200);
    const LONGEST_WORK: Duration = Duration::from_secs(3);

    pub fn let_app_finish(
        desktop: &mut Desktop,
        scene: &Scene,
        working_window: Option<WindowId>,
        pacer: &Pacer,
    ) -> Option<String> {
        let patience = Patience {
            quiet: Self::QUIET,
            with_changes: Self::LONGEST_CHANGE,
            with_work: Self::LONGEST_WORK,
            in_total: Self::LONGEST_CHANGE + Self::LONGEST_WORK,
        };
        let window = Self::window_at_work(Some(scene), working_window);
        let mut app = AppAtWork {
            find_scene: || Ok(scene.clone()),
            window,
            meter: window.map(|window| desktop.restless_apps.meter_for(window)),
            commands: &mut desktop.commands,
            waits_for_every_command: false,
            place_that_never_rests: window
                .and_then(|window| desktop.restless_places.place_in(window)),
        };
        let stability = StabilityWatcher::wait(&mut app, patience, pacer);
        let meter = app.meter;
        if SceneCapturer::is_app_frozen(scene) {
            return Some(Self::APP_IS_STILL_BUSY.to_owned());
        }
        let stability = stability.ok()?;
        Self::remember_if_restless(desktop, meter.as_ref(), stability);
        if let Some(names) = Self::commands_still_running(desktop, window, stability) {
            return Some(format!(
                "{names} is still running, so this image may not show its result yet; wait_stable waits until it ends"
            ));
        }
        match stability {
            Stability::Stable => None,
            Stability::StillWorking => Some(Self::APP_IS_STILL_BUSY.to_owned()),
            Stability::StillLoading { .. } => Some(Self::APP_IS_STILL_LOADING.to_owned()),
            Stability::StillChanging => Some(Self::PICTURE_STILL_MOVES.to_owned()),
        }
    }

    pub fn wait_until_stable(
        desktop: &mut Desktop,
        find_scene: impl Fn(&Desktop) -> Result<Scene>,
        working_window: Option<WindowId>,
        quiet: Duration,
        timeout: Duration,
        pacer: &Pacer,
    ) -> Result<Option<String>> {
        let patience = Patience {
            quiet,
            with_changes: timeout,
            with_work: Self::LONGEST_WORK,
            in_total: timeout,
        };
        let window = Self::window_at_work(find_scene(desktop).ok().as_ref(), working_window);
        let mut commands = std::mem::take(&mut desktop.commands);
        let mut app = AppAtWork {
            find_scene: || find_scene(desktop),
            window,
            meter: window.map(|window| desktop.restless_apps.meter_for(window)),
            commands: &mut commands,
            waits_for_every_command: true,
            place_that_never_rests: None,
        };
        let stability = StabilityWatcher::wait(&mut app, patience, pacer);
        let meter = app.meter;
        desktop.commands = commands;
        let stability = stability?;
        Self::remember_if_restless(desktop, meter.as_ref(), stability);
        let limit = timeout.as_millis();
        if let Some(names) = Self::commands_still_running(desktop, window, stability) {
            return Ok(Some(format!("{names} is still running after {limit} ms")));
        }
        Ok(match stability {
            Stability::Stable => None,
            Stability::StillWorking => {
                Some("nothing moves any more, but the app is still busy".to_owned())
            }
            Stability::StillLoading { .. } => Some(format!(
                "something small still keeps turning after {limit} ms, like a loading sign"
            )),
            Stability::StillChanging => Some(format!("still changing after {limit} ms")),
        })
    }

    fn window_at_work(scene: Option<&Scene>, working_window: Option<WindowId>) -> Option<WindowId> {
        scene
            .and_then(|scene| Some(scene.window.as_ref()?.id))
            .or(working_window)
    }

    fn commands_still_running(
        desktop: &mut Desktop,
        window: Option<WindowId>,
        stability: Stability,
    ) -> Option<String> {
        window
            .filter(|_| stability != Stability::Stable)
            .and_then(|window| desktop.commands.stop_waiting_for_those_in(window))
    }

    fn remember_if_restless(
        desktop: &mut Desktop,
        meter: Option<&WorkMeter>,
        stability: Stability,
    ) {
        let Some(meter) = meter else {
            return;
        };
        match stability {
            Stability::StillWorking if meter.time_watched() >= Self::LONGEST_WORK => desktop
                .restless_apps
                .remember(meter.window(), meter.average_cores()),
            Stability::StillLoading { sign } => {
                desktop.restless_places.remember(meter.window(), sign);
            }
            _ => {}
        }
    }
}
