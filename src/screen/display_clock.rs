use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

pub struct DisplayClock {
    read_at: Instant,
    seconds_since_refresh: f64,
    seconds_per_frame: f64,
}

impl DisplayClock {
    const USUAL_FRAMES_PER_SECOND: f64 = 60.0;
    const SECONDS_BEFORE_REFRESH: f64 = 0.003;
    const SHORTEST_SHARE_OF_STEP: f64 = 0.4;

    pub fn read() -> Self {
        let mut timing = DWM_TIMING_INFO {
            cbSize: size_of::<DWM_TIMING_INFO>() as u32,
            ..Default::default()
        };
        let (mut now, mut ticks_per_second) = (0, 0);
        let is_known = unsafe {
            DwmGetCompositionTimingInfo(HWND::default(), &mut timing).is_ok()
                && QueryPerformanceFrequency(&mut ticks_per_second).is_ok()
                && QueryPerformanceCounter(&mut now).is_ok()
        };
        let read_at = Instant::now();
        let (refresh, ticks_per_frame) = (timing.qpcVBlank, timing.qpcRefreshPeriod);
        if !is_known || ticks_per_frame == 0 {
            return Self {
                read_at,
                seconds_since_refresh: 0.0,
                seconds_per_frame: 1.0 / Self::USUAL_FRAMES_PER_SECOND,
            };
        }
        let seconds = |ticks: f64| ticks / ticks_per_second as f64;
        Self {
            read_at,
            seconds_since_refresh: seconds((now - refresh as i64) as f64),
            seconds_per_frame: seconds(ticks_per_frame as f64),
        }
    }

    pub const fn time_until_cursor_is_seen() -> Duration {
        Duration::from_millis((Self::SECONDS_BEFORE_REFRESH * 1000.0) as u64)
    }

    pub fn time_until_window_is_seen(&self) -> Duration {
        Self::time_until_cursor_is_seen() + Duration::from_secs_f64(self.seconds_per_frame)
    }

    pub fn time_until_step(&self, usual_step: Duration) -> Duration {
        let steps_per_frame = (self.seconds_per_frame / usual_step.as_secs_f64())
            .round()
            .max(1.0);
        let step = self.seconds_per_frame / steps_per_frame;
        let phase = (self.seconds_since_refresh
            + self.read_at.elapsed().as_secs_f64()
            + Self::SECONDS_BEFORE_REFRESH)
            .rem_euclid(step);
        let rest = step - phase;
        let is_too_soon = rest < step * Self::SHORTEST_SHARE_OF_STEP;
        Duration::from_secs_f64(if is_too_soon { rest + step } else { rest })
    }
}
