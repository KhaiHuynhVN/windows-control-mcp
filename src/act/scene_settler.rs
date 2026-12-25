use std::time::Duration;

use anyhow::Result;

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
    ) -> Option<&'static str> {
        let patience = Patience {
            quiet: Self::QUIET,
            with_changes: Self::LONGEST_CHANGE,
            with_work: Self::LONGEST_WORK,
            in_total: Self::LONGEST_CHANGE + Self::LONGEST_WORK,
        };
        let mut meter = Self::meter_for(desktop, Some(scene), working_window);
        let stability = Self::watch(|| Ok(scene.clone()), &mut meter, patience, pacer);
        if SceneCapturer::is_app_frozen(scene) {
            return Some(Self::APP_IS_STILL_BUSY);
        }
        Self::remember_if_restless(desktop, meter.as_ref(), &stability);
        match stability {
            Ok(Stability::StillWorking) => Some(Self::APP_IS_STILL_BUSY),
            Ok(Stability::StillChanging) => Some(Self::PICTURE_STILL_MOVES),
            Ok(Stability::Stable) | Err(_) => None,
        }
    }

    pub fn wait_until_stable(
        desktop: &mut Desktop,
        find_scene: impl Fn(&Desktop) -> Result<Scene>,
        working_window: Option<WindowId>,
        quiet: Duration,
        timeout: Duration,
        pacer: &Pacer,
    ) -> Result<Stability> {
        let patience = Patience {
            quiet,
            with_changes: timeout,
            with_work: Self::LONGEST_WORK,
            in_total: timeout,
        };
        let mut meter = Self::meter_for(desktop, find_scene(desktop).ok().as_ref(), working_window);
        let stability = Self::watch(|| find_scene(desktop), &mut meter, patience, pacer);
        Self::remember_if_restless(desktop, meter.as_ref(), &stability);
        stability
    }

    fn meter_for(
        desktop: &Desktop,
        scene: Option<&Scene>,
        working_window: Option<WindowId>,
    ) -> Option<WorkMeter> {
        scene
            .and_then(|scene| Some(scene.window.as_ref()?.id))
            .or(working_window)
            .map(|window| desktop.restless_apps.meter_for(window))
    }

    fn watch(
        find_scene: impl Fn() -> Result<Scene>,
        meter: &mut Option<WorkMeter>,
        patience: Patience,
        pacer: &Pacer,
    ) -> Result<Stability> {
        StabilityWatcher::wait(
            || SceneCapturer::capture(&find_scene()?),
            || find_scene().is_ok_and(|scene| SceneCapturer::is_app_frozen(&scene)),
            || meter.as_mut().is_some_and(WorkMeter::is_app_working),
            patience,
            pacer,
        )
    }

    fn remember_if_restless(
        desktop: &mut Desktop,
        meter: Option<&WorkMeter>,
        stability: &Result<Stability>,
    ) {
        if let (Some(meter), Ok(Stability::StillWorking)) = (meter, stability)
            && meter.time_watched() >= Self::LONGEST_WORK
        {
            desktop
                .restless_apps
                .remember(meter.window(), meter.average_cores());
        }
    }
}
