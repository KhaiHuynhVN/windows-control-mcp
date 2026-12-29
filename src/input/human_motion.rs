use std::f64::consts::TAU;
use std::time::Duration;

use super::chance::Chance;
use super::models::{Motion, Shake, Stroke};
use super::stroke_planner::StrokePlanner;
use crate::geometry::{Point, Route};

pub struct HumanMotion {
    route: Route,
    strokes: Vec<Stroke>,
    shakes: Vec<Shake>,
    shake_at_full_speed: f64,
    full_speed: f64,
    scale: f64,
    seconds: f64,
    haste: f64,
}

impl HumanMotion {
    const TREMOR_HERTZ: [f64; 2] = [7.5, 12.0];
    const TREMOR_WEIGHT: [f64; 2] = [0.4, 0.8];
    const DRIFT_HERTZ: [f64; 2] = [1.2, 3.5];
    const DRIFT_WEIGHT: [f64; 2] = [0.4, 0.9];
    const LEAST_SHAKE: [f64; 2] = [1.0, 2.0];
    const SHAKE_PER_SPEED: [f64; 2] = [0.0020, 0.0045];
    const LARGEST_SHAKE: [f64; 2] = [5.0, 10.0];
    const SHAKE_LEFT_WHEN_TRACING: f64 = 0.8;
    const SECONDS_BETWEEN_PLACES: f64 = 0.004;
    const SPEED_READINGS: u32 = 200;

    pub fn towards(route: Route, wanted: Option<Duration>, scale_percent: u32) -> Self {
        let mut chance = Chance::new();
        let scale = f64::from(scale_percent) / 100.0;
        let strokes = StrokePlanner::travel(route.length() / scale, &mut chance);
        Self::assemble(route, strokes, wanted, scale, &mut chance)
    }

    pub fn tracing(route: Route, wanted: Option<Duration>, scale_percent: u32) -> Self {
        let mut chance = Chance::new();
        let scale = f64::from(scale_percent) / 100.0;
        let strokes = StrokePlanner::trace(route.length() / scale, route.leg_count(), &mut chance);
        let mut motion = Self::assemble(route, strokes, wanted, scale, &mut chance);
        motion.shake_at_full_speed *= Self::SHAKE_LEFT_WHEN_TRACING;
        motion
    }

    fn assemble(
        route: Route,
        strokes: Vec<Stroke>,
        wanted: Option<Duration>,
        scale: f64,
        chance: &mut Chance,
    ) -> Self {
        let unhurried_seconds = strokes.iter().map(Stroke::ends_at).fold(0.0, f64::max);
        let seconds = wanted.map_or(unhurried_seconds, |wanted| wanted.as_secs_f64());
        let haste = unhurried_seconds / seconds;
        let full_speed = (0..=Self::SPEED_READINGS)
            .map(|reading| f64::from(reading) / f64::from(Self::SPEED_READINGS))
            .map(|progress| Self::speed_of(&strokes, unhurried_seconds * progress))
            .fold(0.0, f64::max);
        let shake = (chance.between(Self::LEAST_SHAKE)
            + full_speed * haste * chance.between(Self::SHAKE_PER_SPEED))
        .min(chance.between(Self::LARGEST_SHAKE));
        Self {
            route,
            strokes,
            shakes: Self::shakes(chance),
            shake_at_full_speed: shake,
            full_speed,
            scale,
            seconds,
            haste,
        }
    }

    fn shakes(chance: &mut Chance) -> Vec<Shake> {
        let tremor = (Self::TREMOR_HERTZ, Self::TREMOR_WEIGHT);
        let drift = (Self::DRIFT_HERTZ, Self::DRIFT_WEIGHT);
        [tremor, tremor, tremor, drift, drift]
            .into_iter()
            .map(|(hertz, weight)| Shake {
                weight: chance.between(weight),
                hertz: chance.between(hertz),
                phase: chance.between([0.0, TAU]),
                direction: chance.between([0.0, TAU]),
            })
            .collect()
    }

    fn shake_at(&self, now: f64) -> [f64; 2] {
        if self.full_speed == 0.0 {
            return [0.0; 2];
        }
        let speed = Self::speed_of(&self.strokes, now * self.haste);
        let size = self.shake_at_full_speed * speed / self.full_speed;
        Self::sum(self.shakes.iter().map(|shake| shake.swing_at(now))).map(|swing| swing * size)
    }

    fn speed_of(strokes: &[Stroke], seconds: f64) -> f64 {
        let half_step = Self::SECONDS_BETWEEN_PLACES / 2.0;
        let [before, after] = [seconds - half_step, seconds + half_step]
            .map(|moment| Self::offset_of(strokes, moment));
        (after[0] - before[0]).hypot(after[1] - before[1]) / Self::SECONDS_BETWEEN_PLACES
    }

    fn offset_of(strokes: &[Stroke], seconds: f64) -> [f64; 2] {
        Self::sum(strokes.iter().map(|stroke| stroke.offset_at(seconds)))
    }

    fn sum(offsets: impl Iterator<Item = [f64; 2]>) -> [f64; 2] {
        offsets.fold([0.0; 2], |total, offset| {
            [total[0] + offset[0], total[1] + offset[1]]
        })
    }
}

impl Motion for HumanMotion {
    fn route(&self) -> &Route {
        &self.route
    }

    fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.seconds)
    }

    fn distance_at(&self, elapsed: Duration) -> f64 {
        let now = elapsed.as_secs_f64();
        if now >= self.seconds {
            return self.route.length();
        }
        let [along, _] = Self::offset_of(&self.strokes, now * self.haste);
        along * self.scale
    }

    fn place_at(&self, elapsed: Duration) -> Point {
        let now = elapsed.as_secs_f64();
        if now >= self.seconds {
            return self.route.end();
        }
        let [_, aside] = Self::offset_of(&self.strokes, now * self.haste);
        let shake = self.shake_at(now);
        let on_route = self.route.place_after(self.distance_at(elapsed));
        let across = self.route.sideways();
        Point::nearest_to(
            [0, 1].map(|axis| on_route[axis] + (across[axis] * aside + shake[axis]) * self.scale),
        )
    }
}
