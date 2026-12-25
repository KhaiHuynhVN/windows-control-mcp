use std::collections::HashMap;
use std::time::Duration;

use super::models::{RestlessApp, WindowId};
use super::window_finder::WindowFinder;
use super::work_meter::WorkMeter;
use super::work_reader::WorkReader;

#[derive(Default)]
pub struct RestlessApps {
    by_window_owner: HashMap<u32, RestlessApp>,
}

impl RestlessApps {
    const SHORTEST_TELLING_PAUSE: Duration = Duration::from_millis(500);
    const LEAST_SHARE_OF_USUAL_WORK: f64 = 0.75;

    pub fn remember(&mut self, window: WindowId, usual_cores: f64) {
        let app = RestlessApp {
            usual_cores,
            last_reading: WorkReader::read_app_of(window),
        };
        self.by_window_owner
            .insert(WindowFinder::process_id(window.handle()), app);
    }

    pub fn forget_those_that_rested(&mut self) {
        self.by_window_owner.retain(|_, app| {
            if app.last_reading.taken_at.elapsed() < Self::SHORTEST_TELLING_PAUSE {
                return true;
            }
            let reading = WorkReader::read_again(&app.last_reading);
            let cores = reading.cores_used_since(&app.last_reading);
            let has_rested = cores < app.usual_cores * Self::LEAST_SHARE_OF_USUAL_WORK;
            app.usual_cores = app.usual_cores.min(cores);
            app.last_reading = reading;
            !has_rested
        });
    }

    pub fn meter_for(&self, window: WindowId) -> WorkMeter {
        let usual_cores = self
            .by_window_owner
            .get(&WindowFinder::process_id(window.handle()))
            .map_or(0.0, |app| app.usual_cores);
        WorkMeter::new(window, usual_cores)
    }
}
