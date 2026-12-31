use std::hash::{BuildHasher, RandomState};

pub struct Chance {
    seed: RandomState,
    draw_count: u64,
}

impl Chance {
    const FRACTION_BITS: u32 = 53;
    const DRAWS_THAT_MAKE_A_BELL: u32 = 3;
    const DRAWS_TO_DEVIATIONS: f64 = 2.0;

    pub fn new() -> Self {
        Self {
            seed: RandomState::new(),
            draw_count: 0,
        }
    }

    pub fn happens(&mut self, probability: f64) -> bool {
        self.fraction() < probability
    }

    pub fn between(&mut self, [lowest, highest]: [f64; 2]) -> f64 {
        lowest + (highest - lowest) * self.fraction()
    }

    pub fn around_one(&mut self, spread: f64) -> f64 {
        let draws: f64 = (0..Self::DRAWS_THAT_MAKE_A_BELL)
            .map(|_| self.fraction() - 0.5)
            .sum();
        (spread * draws * Self::DRAWS_TO_DEVIATIONS).exp()
    }

    pub fn pick<Choice: Copy>(&mut self, choices: &[(f64, Choice)]) -> Option<Choice> {
        let whole_weight: f64 = choices.iter().map(|(weight, _)| weight).sum();
        let mut rest = self.between([0.0, whole_weight]);
        choices
            .iter()
            .find(|(weight, _)| {
                rest -= weight;
                rest < 0.0
            })
            .or(choices.last())
            .map(|&(_, choice)| choice)
    }

    fn fraction(&mut self) -> f64 {
        self.draw_count += 1;
        let bits = self.seed.hash_one(self.draw_count) >> (u64::BITS - Self::FRACTION_BITS);
        bits as f64 / (1u64 << Self::FRACTION_BITS) as f64
    }
}
