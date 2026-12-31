use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::element::Passage;
use crate::geometry::Point;
use crate::screen::{Detail, EncodedImage};
use crate::view::Scene;
use crate::window::WindowInfo;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Ring {
    pub place: Point,
    pub window: Option<WindowInfo>,
    pub passage: Option<Passage>,
    pub scene: Scene,
    pub image: EncodedImage,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RingToAnswer {
    pub ring: Ring,
    pub seconds_ago: f64,
    pub skipped_rings: usize,
}

pub enum WaitEnd {
    Rang(Box<RingToAnswer>),
    OutOfTime,
    EndedByLaterCall,
}

struct UnansweredRing {
    ring: Ring,
    rang_at: Instant,
    skipped_rings: usize,
}

#[derive(Default)]
pub struct Desk {
    waiter: Option<u64>,
    last_waiter: u64,
    wanted_detail: Detail,
    unanswered: Option<UnansweredRing>,
}

impl Desk {
    const LONGEST_WORTH_ANSWERING: Duration = Duration::from_secs(600);

    pub fn seat_waiter(&mut self, wanted_detail: Detail) -> u64 {
        self.unanswered = self
            .unanswered
            .take()
            .filter(|unanswered| unanswered.rang_at.elapsed() <= Self::LONGEST_WORTH_ANSWERING);
        self.last_waiter += 1;
        self.waiter = Some(self.last_waiter);
        self.wanted_detail = wanted_detail;
        self.last_waiter
    }

    pub fn dismiss(&mut self, waiter: u64) {
        if self.is_waiting(waiter) {
            self.waiter = None;
        }
    }

    pub fn close(&mut self) {
        self.waiter = None;
        self.unanswered = None;
    }

    pub fn is_waiting(&self, waiter: u64) -> bool {
        self.waiter == Some(waiter)
    }

    pub const fn is_someone_waiting(&self) -> bool {
        self.waiter.is_some()
    }

    pub const fn wanted_detail(&self) -> Detail {
        self.wanted_detail
    }

    pub const fn has_unanswered_ring(&self) -> bool {
        self.unanswered.is_some()
    }

    pub fn put(&mut self, ring: Ring, rang_at: Instant) {
        let skipped_rings = self
            .unanswered
            .as_ref()
            .map_or(0, |earlier| earlier.skipped_rings + 1);
        self.unanswered = Some(UnansweredRing {
            ring,
            rang_at,
            skipped_rings,
        });
    }

    pub fn take(&mut self) -> Option<RingToAnswer> {
        self.unanswered.take().map(|unanswered| RingToAnswer {
            ring: unanswered.ring,
            seconds_ago: unanswered.rang_at.elapsed().as_secs_f64(),
            skipped_rings: unanswered.skipped_rings,
        })
    }
}
