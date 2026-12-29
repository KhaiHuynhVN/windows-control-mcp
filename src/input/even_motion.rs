use std::time::Duration;

use super::models::Motion;
use crate::geometry::{Point, Route};

pub struct EvenMotion {
    route: Route,
    duration: Duration,
}

impl EvenMotion {
    pub const fn along(route: Route, duration: Duration) -> Self {
        Self { route, duration }
    }
}

impl Motion for EvenMotion {
    fn route(&self) -> &Route {
        &self.route
    }

    fn duration(&self) -> Duration {
        self.duration
    }

    fn distance_at(&self, elapsed: Duration) -> f64 {
        if elapsed >= self.duration {
            return self.route.length();
        }
        self.route.length() * elapsed.as_secs_f64() / self.duration.as_secs_f64()
    }

    fn place_at(&self, elapsed: Duration) -> Point {
        if elapsed >= self.duration {
            return self.route.end();
        }
        Point::nearest_to(self.route.place_after(self.distance_at(elapsed)))
    }
}
