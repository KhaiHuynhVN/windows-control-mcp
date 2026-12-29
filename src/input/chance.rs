use std::hash::{BuildHasher, RandomState};

pub struct Chance {
    seed: RandomState,
    draw_count: u64,
}

impl Chance {
    const FRACTION_BITS: u32 = 53;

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

    fn fraction(&mut self) -> f64 {
        self.draw_count += 1;
        let bits = self.seed.hash_one(self.draw_count) >> (u64::BITS - Self::FRACTION_BITS);
        bits as f64 / (1u64 << Self::FRACTION_BITS) as f64
    }
}
