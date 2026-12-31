use std::time::Duration;

use crate::geometry::Point;

#[derive(Clone, Copy, Debug)]
pub struct Click {
    pub place: Point,
    pub time_ms: u32,
    pub is_key_held: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClickSeries {
    first: Option<Click>,
    last: Option<Click>,
    count: u32,
}

impl ClickSeries {
    const CLICKS_THAT_RING: u32 = 3;
    const FARTHEST_APART: f64 = 16.0;

    pub fn becomes_ring_with(&mut self, click: Click, longest_gap: Duration) -> bool {
        if self.is_told_twice(click) {
            return false;
        }
        if !click.is_key_held {
            *self = Self::default();
            return false;
        }
        if !self.goes_on_with(click, longest_gap) {
            self.first = Some(click);
            self.count = 0;
        }
        self.last = Some(click);
        self.count += 1;
        self.count == Self::CLICKS_THAT_RING
    }

    fn is_told_twice(&self, click: Click) -> bool {
        self.last
            .is_some_and(|last| last.time_ms == click.time_ms && last.place == click.place)
    }

    fn goes_on_with(&self, click: Click, longest_gap: Duration) -> bool {
        self.first.zip(self.last).is_some_and(|(first, last)| {
            let gap_ms = click.time_ms.wrapping_sub(last.time_ms);
            u128::from(gap_ms) <= longest_gap.as_millis()
                && first.place.distance_to(click.place) <= Self::FARTHEST_APART
        })
    }
}
