use std::time::{Duration, Instant};

use anyhow::Result;

use super::frame_comparer::FrameComparer;
use super::models::{Frame, Patience, Stability};
use crate::input::Pacer;

pub struct StabilityWatcher;

impl StabilityWatcher {
    const CHECK_INTERVAL: Duration = Duration::from_millis(50);
    const LONGEST_FREEZE: Duration = Duration::from_secs(10);

    pub fn wait(
        capture: impl Fn() -> Result<Frame>,
        is_app_frozen: impl Fn() -> bool,
        mut is_app_working: impl FnMut() -> bool,
        patience: Patience,
        pacer: &Pacer,
    ) -> Result<Stability> {
        let started_at = Instant::now();
        let mut frozen_time = Duration::ZERO;
        let mut time_given_to_work = Duration::ZERO;
        let mut last_change_at = started_at;
        let mut last_work_at = started_at;
        let mut previous = None;
        loop {
            let checked_at = Instant::now();
            if is_app_frozen() {
                pacer.pause(Self::CHECK_INTERVAL)?;
                frozen_time += checked_at.elapsed();
                last_change_at = Instant::now();
                if frozen_time >= Self::LONGEST_FREEZE {
                    return Ok(Stability::StillWorking);
                }
                continue;
            }
            let current = capture();
            if !previous
                .as_ref()
                .is_some_and(|previous| Self::is_same_picture(previous, &current))
            {
                last_change_at = Instant::now();
            }
            if is_app_working() {
                last_work_at = Instant::now();
            }
            let is_picture_still = last_change_at.elapsed() >= patience.quiet;
            let is_app_idle = last_work_at.elapsed() >= patience.quiet;
            if is_picture_still && is_app_idle {
                return Ok(Stability::Stable);
            }
            let waited = started_at.elapsed().saturating_sub(frozen_time);
            let time_given_to_changes = waited.saturating_sub(time_given_to_work);
            let is_out_of_patience = waited >= patience.in_total
                || time_given_to_changes >= patience.with_changes
                || time_given_to_work >= patience.with_work;
            if is_out_of_patience {
                return current.map(|_| {
                    if is_picture_still {
                        Stability::StillWorking
                    } else {
                        Stability::StillChanging
                    }
                });
            }
            previous = Some(current);
            pacer.pause(Self::CHECK_INTERVAL)?;
            if is_picture_still {
                time_given_to_work += checked_at.elapsed();
            }
        }
    }

    fn is_same_picture(before: &Result<Frame>, after: &Result<Frame>) -> bool {
        match (before, after) {
            (Ok(before), Ok(after)) => {
                !FrameComparer::compare(before, after).is_noticeable_in(after.area)
            }
            _ => false,
        }
    }
}
