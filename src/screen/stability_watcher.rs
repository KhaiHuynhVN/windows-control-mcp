use std::time::{Duration, Instant};

use anyhow::Result;

use super::frame_comparer::FrameComparer;
use super::loading_sign::LoadingSign;
use super::models::{Frame, FrameChange, Patience, Stability, WatchedApp};
use crate::geometry::Area;
use crate::input::Pacer;

pub struct StabilityWatcher;

impl StabilityWatcher {
    const CHECK_INTERVAL: Duration = Duration::from_millis(50);
    const LONGEST_FREEZE: Duration = Duration::from_secs(10);

    pub fn wait(app: &mut impl WatchedApp, patience: Patience, pacer: &Pacer) -> Result<Stability> {
        let started_at = Instant::now();
        let mut frozen_time = Duration::ZERO;
        let mut time_given_to_work = Duration::ZERO;
        let mut time_given_to_tasks = Duration::ZERO;
        let mut last_change_at = started_at;
        let mut last_work_at = started_at;
        let mut loading_sign = LoadingSign::default();
        let mut previous = None;
        loop {
            let checked_at = Instant::now();
            if app.is_frozen() {
                pacer.pause(Self::CHECK_INTERVAL)?;
                frozen_time += checked_at.elapsed();
                last_change_at = Instant::now();
                if frozen_time >= Self::LONGEST_FREEZE {
                    return Ok(Stability::StillWorking);
                }
                continue;
            }
            let current = app.capture();
            match Self::change_between(previous.as_ref(), &current) {
                Some((change, watched)) if !change.redraws_picture_of(watched) => {
                    loading_sign.notice(&change, app.place_that_never_rests());
                }
                _ => last_change_at = Instant::now(),
            }
            if app.is_working() {
                last_work_at = Instant::now();
            }
            let is_picture_still = last_change_at.elapsed() >= patience.quiet;
            let is_app_idle = last_work_at.elapsed() >= patience.quiet;
            let has_app_settled = is_picture_still && is_app_idle;
            let waited = started_at.elapsed().saturating_sub(frozen_time);
            let time_given_to_changes = waited
                .saturating_sub(time_given_to_work)
                .saturating_sub(time_given_to_tasks);
            let is_tired_of_app = time_given_to_changes >= patience.with_changes
                || time_given_to_work >= patience.with_work;
            let sign = loading_sign.place_if_moving();
            let is_task_under_way = (has_app_settled || is_tired_of_app)
                && (sign.is_some() || app.is_running_command());
            if has_app_settled && !is_task_under_way {
                return Ok(Stability::Stable);
            }
            let is_out_of_patience =
                waited >= patience.in_total || (is_tired_of_app && !is_task_under_way);
            if is_out_of_patience {
                return current.map(|_| match sign {
                    Some(place) => Stability::StillLoading { sign: place },
                    None if is_picture_still => Stability::StillWorking,
                    None => Stability::StillChanging,
                });
            }
            previous = Some(current);
            pacer.pause(Self::CHECK_INTERVAL)?;
            if is_task_under_way {
                time_given_to_tasks += checked_at.elapsed();
            } else if is_picture_still {
                time_given_to_work += checked_at.elapsed();
            }
        }
    }

    fn change_between(
        previous: Option<&Result<Frame>>,
        current: &Result<Frame>,
    ) -> Option<(FrameChange, Area)> {
        match (previous?, current) {
            (Ok(before), Ok(after)) => Some((FrameComparer::compare(before, after), after.area)),
            _ => None,
        }
    }
}
