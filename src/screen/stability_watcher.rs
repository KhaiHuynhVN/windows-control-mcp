use std::time::{Duration, Instant};

use anyhow::Result;

use super::frame_comparer::FrameComparer;
use super::models::Frame;
use crate::input::Pacer;

pub struct StabilityWatcher;

impl StabilityWatcher {
    const CHECK_INTERVAL: Duration = Duration::from_millis(50);
    const LONGEST_BUSY_TIME: Duration = Duration::from_secs(10);

    pub fn wait(
        capture: impl Fn() -> Result<Frame>,
        is_app_busy: impl Fn() -> bool,
        quiet: Duration,
        timeout: Duration,
        pacer: &Pacer,
    ) -> Result<bool> {
        let started_at = Instant::now();
        let mut busy_time = Duration::ZERO;
        let mut last_change_at = started_at;
        let mut previous = None;
        loop {
            let checked_at = Instant::now();
            if is_app_busy() {
                pacer.pause(Self::CHECK_INTERVAL)?;
                busy_time += checked_at.elapsed();
                last_change_at = Instant::now();
                if busy_time >= Self::LONGEST_BUSY_TIME {
                    return Ok(false);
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
            if last_change_at.elapsed() >= quiet {
                return Ok(true);
            }
            if started_at.elapsed() >= timeout + busy_time {
                return current.map(|_| false);
            }
            previous = Some(current);
            pacer.pause(Self::CHECK_INTERVAL)?;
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
