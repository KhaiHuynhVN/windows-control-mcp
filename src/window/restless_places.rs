use std::collections::HashMap;
use std::thread;
use std::time::Duration;

use super::models::WindowId;
use super::window_finder::WindowFinder;
use crate::geometry::Area;
use crate::screen::{FrameComparer, ScreenCapturer};

#[derive(Default)]
pub struct RestlessPlaces {
    by_window: HashMap<WindowId, Area>,
}

impl RestlessPlaces {
    const MARGIN: i32 = 4;
    const LOOKS_THAT_TELL: u32 = 4;
    const PAUSE_BETWEEN_LOOKS: Duration = Duration::from_millis(40);

    pub fn remember(&mut self, window: WindowId, place: Area) {
        let corner = Self::corner_of(window);
        self.by_window.insert(
            window,
            place
                .grown_by(Self::MARGIN)
                .moved_by(-corner.left, -corner.top),
        );
    }

    pub fn place_in(&self, window: WindowId) -> Option<Area> {
        let corner = Self::corner_of(window);
        self.by_window
            .get(&window)
            .map(|place| place.moved_by(corner.left, corner.top))
    }

    pub fn forget_if_it_rests_in(&mut self, window: WindowId) {
        let has_come_to_rest = self
            .place_in(window)
            .is_some_and(|place| !Self::is_moving(place));
        if has_come_to_rest {
            self.by_window.remove(&window);
        }
    }

    fn is_moving(place: Area) -> bool {
        let Ok(first_look) = ScreenCapturer::capture(place) else {
            return false;
        };
        (1..Self::LOOKS_THAT_TELL).any(|_| {
            thread::sleep(Self::PAUSE_BETWEEN_LOOKS);
            ScreenCapturer::capture(place)
                .is_ok_and(|look| FrameComparer::compare(&first_look, &look).area.is_some())
        })
    }

    fn corner_of(window: WindowId) -> Area {
        WindowFinder::visible_area(window.handle())
    }
}
