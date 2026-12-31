use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::sync::watch;
use tokio::time::{self, Instant};

use super::models::{Desk, RingToAnswer, WaitEnd};
use super::newest_listener::NewestListener;
use super::ring_catcher::RingCatcher;
use crate::input::RingGesture;
use crate::screen::Detail;

#[derive(Clone)]
pub struct Bell {
    desk: watch::Sender<Desk>,
    gesture: Arc<Mutex<Option<RingGesture>>>,
    newest_listener: NewestListener,
}

struct Seat {
    waiter: u64,
    desk: watch::Sender<Desk>,
}

impl Bell {
    pub fn new() -> Result<Self> {
        Ok(Self {
            desk: watch::Sender::new(Desk::default()),
            gesture: Arc::default(),
            newest_listener: NewestListener::new()?,
        })
    }

    pub async fn next_ring(
        &self,
        wanted_detail: Detail,
        longest_wait: Duration,
    ) -> Result<WaitEnd> {
        let deadline = Instant::now() + longest_wait;
        self.listen()?;
        self.newest_listener.become_this_process();
        let seat = Seat::take(&self.desk, wanted_detail);
        let mut news = self.desk.subscribe();
        loop {
            let has_news =
                |desk: &Desk| !desk.is_waiting(seat.waiter) || desk.has_unanswered_ring();
            let is_still_waiting = match time::timeout_at(deadline, news.wait_for(has_news)).await {
                Ok(desk) => desk
                    .context("nobody listens for the user's ring any more")?
                    .is_waiting(seat.waiter),
                Err(_) => return Ok(WaitEnd::OutOfTime),
            };
            if !is_still_waiting {
                return Ok(WaitEnd::EndedByLaterCall);
            }
            if let Some(ring) = self.take_ring() {
                return Ok(WaitEnd::Rang(Box::new(ring)));
            }
        }
    }

    pub fn listen(&self) -> Result<()> {
        let mut gesture = self.gesture();
        if let Some(gesture) = gesture.as_mut() {
            return gesture.replace_hook_that_windows_may_have_dropped();
        }
        let (rings, places) = mpsc::channel();
        *gesture = Some(RingGesture::listen(rings)?);
        let (desk, newest_listener) = (self.desk.clone(), self.newest_listener);
        thread::spawn(move || RingCatcher::new(desk, newest_listener).catch_all(&places));
        Ok(())
    }

    pub fn stop(&self) -> bool {
        let was_listening = self.gesture().take().is_some();
        self.newest_listener.resign();
        self.desk.send_modify(Desk::close);
        was_listening
    }

    fn take_ring(&self) -> Option<RingToAnswer> {
        let mut ring = None;
        self.desk.send_modify(|desk| ring = desk.take());
        ring
    }

    fn gesture(&self) -> MutexGuard<'_, Option<RingGesture>> {
        self.gesture.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Seat {
    fn take(desk: &watch::Sender<Desk>, wanted_detail: Detail) -> Self {
        let mut waiter = 0;
        desk.send_modify(|desk| waiter = desk.seat_waiter(wanted_detail));
        Self {
            waiter,
            desk: desk.clone(),
        }
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.desk.send_modify(|desk| desk.dismiss(self.waiter));
    }
}
