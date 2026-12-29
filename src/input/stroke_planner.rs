use super::chance::Chance;
use super::models::{PushStyle, Stroke};

pub struct StrokePlanner<'motion> {
    chance: &'motion mut Chance,
    style: PushStyle,
    tempo: f64,
    strokes: Vec<Stroke>,
    place: [f64; 2],
    now: f64,
}

impl<'motion> StrokePlanner<'motion> {
    const TRAVELLING: PushStyle = PushStyle {
        length: [180.0, 450.0],
        seconds: [0.18, 0.34],
        stray_per_length: [-0.075, 0.075],
        farthest_stray: 80.0,
    };
    const TRACING: PushStyle = PushStyle {
        length: [110.0, 240.0],
        seconds: [0.22, 0.40],
        stray_per_length: [-0.02, 0.02],
        farthest_stray: 8.0,
    };
    const TEMPO: [f64; 2] = [0.85, 1.25];
    const PUSH_WEIGHT: [f64; 2] = [0.5, 1.5];
    const WEIGHT_LEFT_FOR_LAST_PUSH: [f64; 2] = [0.35, 0.75];
    const EXTRA_SECONDS_PER_PIXEL: f64 = 0.000_25;
    const SHARE_OF_PUSH_BEFORE_NEXT: [f64; 2] = [0.35, 0.80];
    const STRAY_KEPT: [f64; 2] = [0.5, 0.9];

    const DESK_ROOM_AT_FIRST: [f64; 2] = [300.0, 2600.0];
    const DESK_ROOM_AFTER_LIFTING: [f64; 2] = [700.0, 2000.0];
    const DRIFT_PER_SWEEP: [f64; 2] = [-0.04, 0.04];
    const SECONDS_BEFORE_LIFTING: [f64; 2] = [0.0, 0.06];
    const SECONDS_IN_THE_AIR: [f64; 2] = [0.17, 0.38];
    const SECONDS_AFTER_LANDING: [f64; 2] = [0.03, 0.09];
    const SECONDS_OF_SLIP: [f64; 2] = [0.03, 0.06];
    const SLIP: [f64; 2] = [-5.0, 5.0];

    const CHANCE_OF_OVERSHOOT: f64 = 0.45;
    const OVERSHOOT_PER_LENGTH: [f64; 2] = [0.01, 0.06];
    const FARTHEST_OVERSHOOT: f64 = 30.0;
    const UNDERSHOOT_PER_LENGTH: [f64; 2] = [0.02, 0.10];
    const FARTHEST_UNDERSHOOT: f64 = 60.0;
    const SIDE_MISS_PER_LENGTH: [f64; 2] = [-0.03, 0.03];
    const FARTHEST_SIDE_MISS: f64 = 20.0;
    const SECONDS_BEFORE_CORRECTING: [f64; 2] = [-0.07, 0.10];
    const SECONDS_OF_CORRECTION: [f64; 2] = [0.13, 0.27];
    const MISS_THAT_MAY_NEED_TWO_CORRECTIONS: f64 = 8.0;
    const CHANCE_OF_TWO_CORRECTIONS: f64 = 0.3;
    const MISS_LEFT_BY_FIRST_CORRECTION: [f64; 2] = [0.15, 0.35];

    pub fn travel(distance: f64, chance: &'motion mut Chance) -> Vec<Stroke> {
        let mut planner = Self::new(Self::TRAVELLING, chance);
        planner.sweep_until_desk_suffices(distance);
        planner.miss_and_correct(distance);
        planner.strokes
    }

    pub fn trace(distance: f64, leg_count: usize, chance: &'motion mut Chance) -> Vec<Stroke> {
        let style = PushStyle {
            farthest_stray: Self::TRACING.farthest_stray / leg_count.max(1) as f64,
            ..Self::TRACING
        };
        let mut planner = Self::new(style, chance);
        planner.sweep_until_desk_suffices(distance);
        planner.sweep_to([distance, 0.0]);
        planner.strokes
    }

    fn new(style: PushStyle, chance: &'motion mut Chance) -> Self {
        Self {
            tempo: chance.between(Self::TEMPO),
            chance,
            style,
            strokes: Vec::new(),
            place: [0.0; 2],
            now: 0.0,
        }
    }

    fn sweep_until_desk_suffices(&mut self, distance: f64) {
        let mut room = self.chance.between(Self::DESK_ROOM_AT_FIRST);
        while distance - self.place[0] > room {
            let drift = room * self.chance.between(Self::DRIFT_PER_SWEEP);
            self.sweep_to([self.place[0] + room, self.within_stray(drift)]);
            self.lift_and_put_down();
            room = self.chance.between(Self::DESK_ROOM_AFTER_LIFTING);
        }
    }

    fn miss_and_correct(&mut self, distance: f64) {
        let rest = distance - self.place[0];
        let miss_ahead = if self.chance.happens(Self::CHANCE_OF_OVERSHOOT) {
            (rest * self.chance.between(Self::OVERSHOOT_PER_LENGTH)).min(Self::FARTHEST_OVERSHOOT)
        } else {
            -(rest * self.chance.between(Self::UNDERSHOOT_PER_LENGTH))
                .min(Self::FARTHEST_UNDERSHOOT)
        };
        let miss_aside = (rest * self.chance.between(Self::SIDE_MISS_PER_LENGTH))
            .clamp(-Self::FARTHEST_SIDE_MISS, Self::FARTHEST_SIDE_MISS);
        self.sweep_to([distance + miss_ahead, miss_aside]);
        self.now += self.chance.between(Self::SECONDS_BEFORE_CORRECTING);
        let may_need_two_corrections =
            miss_ahead.hypot(miss_aside) > Self::MISS_THAT_MAY_NEED_TWO_CORRECTIONS;
        if may_need_two_corrections && self.chance.happens(Self::CHANCE_OF_TWO_CORRECTIONS) {
            let left = self.chance.between(Self::MISS_LEFT_BY_FIRST_CORRECTION);
            let seconds = self.chance.between(Self::SECONDS_OF_CORRECTION);
            self.push_to([distance + miss_ahead * left, miss_aside * left], seconds);
            self.now += seconds;
        }
        let seconds = self.chance.between(Self::SECONDS_OF_CORRECTION);
        self.push_to([distance, 0.0], seconds);
    }

    fn sweep_to(&mut self, goal: [f64; 2]) {
        let start = self.place;
        let sweep = [goal[0] - start[0], goal[1] - start[1]];
        let length = sweep[0].hypot(sweep[1]);
        let weights = self.push_weights(length);
        let whole_weight: f64 = weights.iter().sum();
        let (mut covered, mut stray) = (0.0, 0.0);
        for (index, weight) in weights.iter().enumerate() {
            let is_last = index + 1 == weights.len();
            let share = weight / whole_weight;
            covered += share;
            stray = if is_last {
                0.0
            } else {
                let kept = stray * self.chance.between(Self::STRAY_KEPT);
                let added = length * self.chance.between(self.style.stray_per_length);
                self.within_stray(kept + added)
            };
            let seconds = (self.chance.between(self.style.seconds)
                + length * share * Self::EXTRA_SECONDS_PER_PIXEL)
                * self.tempo;
            self.push_to(
                [
                    start[0] + sweep[0] * covered,
                    start[1] + sweep[1] * covered + stray,
                ],
                seconds,
            );
            self.now += seconds * self.chance.between(Self::SHARE_OF_PUSH_BEFORE_NEXT);
        }
        self.now = self.strokes.iter().map(Stroke::ends_at).fold(0.0, f64::max);
    }

    fn push_weights(&mut self, length: f64) -> Vec<f64> {
        let push_count = 1 + (length / self.chance.between(self.style.length)) as usize;
        let mut weights: Vec<f64> = (0..push_count)
            .map(|_| self.chance.between(Self::PUSH_WEIGHT))
            .collect();
        weights[push_count - 1] *= self.chance.between(Self::WEIGHT_LEFT_FOR_LAST_PUSH);
        weights
    }

    fn lift_and_put_down(&mut self) {
        self.now += self.chance.between(Self::SECONDS_BEFORE_LIFTING);
        self.slip();
        self.now += self.chance.between(Self::SECONDS_IN_THE_AIR) * self.tempo;
        self.slip();
        self.now += self.chance.between(Self::SECONDS_AFTER_LANDING);
    }

    fn slip(&mut self) {
        let slips = [0, 1].map(|_| self.chance.between(Self::SLIP));
        let seconds = self.chance.between(Self::SECONDS_OF_SLIP);
        self.push_to(
            [
                self.place[0] + self.within_stray(slips[0]),
                self.place[1] + self.within_stray(slips[1]),
            ],
            seconds,
        );
    }

    fn push_to(&mut self, goal: [f64; 2], seconds: f64) {
        self.strokes.push(Stroke {
            along: goal[0] - self.place[0],
            aside: goal[1] - self.place[1],
            starts_at: self.now,
            lasts: seconds,
        });
        self.place = goal;
    }

    fn within_stray(&self, distance: f64) -> f64 {
        distance.clamp(-self.style.farthest_stray, self.style.farthest_stray)
    }
}
