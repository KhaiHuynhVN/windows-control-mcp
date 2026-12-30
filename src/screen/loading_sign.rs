use std::time::{Duration, Instant};

use super::models::FrameChange;
use crate::geometry::Area;

#[derive(Default)]
pub struct LoadingSign {
    place: Option<Area>,
    last_moved_at: Option<Instant>,
}

impl LoadingSign {
    const LONGEST_PAUSE_BETWEEN_MOVES: Duration = Duration::from_millis(200);

    pub fn notice(&mut self, change: &FrameChange, place_to_ignore: Option<Area>) {
        let Some(moved) = change.area else {
            return;
        };
        let is_ignored = place_to_ignore.is_some_and(|ignored| ignored.enclosing(moved) == ignored);
        if is_ignored {
            return;
        }
        let place = self
            .place_if_moving()
            .map_or(moved, |place| place.enclosing(moved));
        self.place = Some(place);
        self.last_moved_at = Some(Instant::now());
    }

    pub fn place_if_moving(&self) -> Option<Area> {
        self.place.filter(|_| {
            self.last_moved_at
                .is_some_and(|moment| moment.elapsed() < Self::LONGEST_PAUSE_BETWEEN_MOVES)
        })
    }
}
