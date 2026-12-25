use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::models::{WindowId, WorkReading};
use super::work_reader::WorkReader;

pub struct WorkMeter {
    window: WindowId,
    usual_cores: f64,
    started_at: Instant,
    latest_readings: VecDeque<WorkReading>,
    started_at_clock: Option<u64>,
    cycles_used: u64,
}

impl WorkMeter {
    const SPAN: Duration = Duration::from_millis(100);
    const EXTRA_CORES_THAT_MEAN_WORK: f64 = 0.25;

    pub fn new(window: WindowId, usual_cores: f64) -> Self {
        Self {
            window,
            usual_cores,
            started_at: Instant::now(),
            latest_readings: VecDeque::new(),
            started_at_clock: None,
            cycles_used: 0,
        }
    }

    pub const fn window(&self) -> WindowId {
        self.window
    }

    pub fn time_watched(&self) -> Duration {
        self.started_at.elapsed()
    }

    pub fn is_app_working(&mut self) -> bool {
        self.take_reading();
        let cycles_of_late: u64 = self
            .latest_readings
            .iter()
            .zip(self.latest_readings.iter().skip(1))
            .map(|(earlier, later)| later.cycles_since(earlier))
            .sum();
        let since = self
            .latest_readings
            .front()
            .map(|reading| reading.processor_clock);
        self.cores(cycles_of_late, since) >= self.usual_cores + Self::EXTRA_CORES_THAT_MEAN_WORK
    }

    pub fn average_cores(&self) -> f64 {
        self.cores(self.cycles_used, self.started_at_clock)
    }

    fn take_reading(&mut self) {
        let reading = WorkReader::read_app_of(self.window);
        if let Some(previous) = self.latest_readings.back() {
            self.cycles_used += reading.cycles_since(previous);
        }
        self.started_at_clock.get_or_insert(reading.processor_clock);
        self.latest_readings.push_back(reading);
        while self
            .latest_readings
            .get(1)
            .is_some_and(|reading| reading.taken_at.elapsed() >= Self::SPAN)
        {
            self.latest_readings.pop_front();
        }
    }

    fn cores(&self, cycles: u64, since: Option<u64>) -> f64 {
        let (Some(since), Some(latest)) = (since, self.latest_readings.back()) else {
            return 0.0;
        };
        cycles as f64 / latest.processor_clock.saturating_sub(since).max(1) as f64
    }
}
