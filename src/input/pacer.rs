use std::cell::{Cell, RefCell};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, ensure};

use super::block_switch::BlockSwitch;
use super::models::{Hand, Interference};
use super::user_guard::UserGuard;

pub struct Pacer {
    is_cancelled: Box<dyn Fn() -> bool + Send>,
    end_by_user: RefCell<Option<String>>,
    has_ended_elsewhere: Cell<bool>,
    time_given_to_user: Cell<Duration>,
    has_user_touched_same_app: Cell<bool>,
    touch_since_agents_press: Cell<Interference>,
}

impl Pacer {
    const LONGEST_NAP: Duration = Duration::from_millis(15);
    const LONGEST_WAIT_FOR_USER: Duration = Duration::from_secs(30);
    const WAIT_WORTH_TELLING: Duration = Duration::from_millis(200);

    pub fn new(is_cancelled: impl Fn() -> bool + Send + 'static) -> Self {
        Self {
            is_cancelled: Box::new(is_cancelled),
            end_by_user: RefCell::new(None),
            has_ended_elsewhere: Cell::new(false),
            time_given_to_user: Cell::new(Duration::ZERO),
            has_user_touched_same_app: Cell::new(false),
            touch_since_agents_press: Cell::default(),
        }
    }

    pub fn checkpoint(&self) -> Result<()> {
        ensure!(
            !BlockSwitch::is_on(),
            "the user pressed {hotkey} to block all input; only the user can press {hotkey} again to allow it",
            hotkey = BlockSwitch::HOTKEY
        );
        ensure!(
            !UserGuard::is_cancelled(),
            "the user pressed Esc to cancel; ask them how to go on"
        );
        if let Some(reason) = self.end_by_user.borrow().as_ref() {
            return Err(anyhow!(reason.clone()));
        }
        ensure!(!(self.is_cancelled)(), "the client cancelled this call");
        UserGuard::remember_front_window();
        Ok(())
    }

    pub fn pause(&self, duration: Duration) -> Result<()> {
        let deadline = Instant::now() + duration;
        loop {
            self.checkpoint()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            thread::sleep(remaining.min(Self::LONGEST_NAP));
        }
    }

    pub fn wait_until(
        &self,
        timeout: Duration,
        interval: Duration,
        mut is_done: impl FnMut() -> bool,
    ) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            self.checkpoint()?;
            if is_done() {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            self.pause(interval)?;
        }
    }

    pub fn give_way(&self, hand: Hand) -> Result<Interference> {
        self.checkpoint()?;
        if UserGuard::is_agent_holding_button() {
            return Ok(Interference::default());
        }
        let started_at = Instant::now();
        let mut interference = Interference::default();
        loop {
            self.wait_for_user(hand, started_at)?;
            interference = interference.together_with(UserGuard::take_interference(hand));
            if UserGuard::is_out_of_the_way(hand) {
                break;
            }
        }
        self.time_given_to_user
            .set(self.time_given_to_user.get() + started_at.elapsed());
        let has_reached_an_app = interference.has_clicked || interference.has_typed;
        if has_reached_an_app && UserGuard::is_agent_in_control() {
            if let Some(window) = UserGuard::window_user_switched_to() {
                return Err(self.end(format!(
                    "the user switched to {window}, so nothing more was sent and it did not land there; call act again to bring your window back if the task should go on"
                )));
            }
            self.has_user_touched_same_app.set(true);
            self.touch_since_agents_press.set(
                self.touch_since_agents_press
                    .get()
                    .together_with(interference),
            );
        }
        UserGuard::take_hands();
        Ok(interference)
    }

    pub fn give_way_before_keys(&self) -> Result<()> {
        self.give_way(Hand::Keyboard)?;
        let touch = self.touch_since_agents_press.get();
        let what_user_did = if touch.has_clicked {
            "clicked in this app"
        } else if touch.has_left_typing_place {
            "pressed a key that can move the keyboard focus"
        } else {
            return Ok(());
        };
        Err(self.end(format!(
            "the user {what_user_did}, so nothing more was sent in case it lands in the wrong place; look again, click where it should go and send the rest"
        )))
    }

    pub fn forget_touch_in_same_app(&self) {
        self.touch_since_agents_press.take();
    }

    pub fn has_user_left(&self) -> bool {
        self.has_ended_elsewhere.get() || UserGuard::has_user_just_left()
    }

    pub fn describe_user(&self) -> Option<String> {
        let waited = self.time_given_to_user.get();
        let is_result_uncertain =
            self.has_user_touched_same_app.get() && self.end_by_user.borrow().is_none();
        let notes = [
            (waited >= Self::WAIT_WORTH_TELLING).then(|| {
                format!(
                    "waited {:.1}s for the user to let go of the mouse and keyboard",
                    waited.as_secs_f64()
                )
            }),
            is_result_uncertain.then(|| {
                "the user clicked or typed in this app meanwhile, so check the result".to_owned()
            }),
        ];
        let notes: Vec<String> = notes.into_iter().flatten().collect();
        (!notes.is_empty()).then(|| notes.join("; "))
    }

    fn wait_for_user(&self, hand: Hand, started_at: Instant) -> Result<()> {
        while !UserGuard::is_out_of_the_way(hand) {
            if started_at.elapsed() >= Self::LONGEST_WAIT_FOR_USER {
                return Err(self.end(format!(
                    "the user has kept using the mouse or keyboard for {} s; ask them before trying again",
                    Self::LONGEST_WAIT_FOR_USER.as_secs()
                )));
            }
            thread::sleep(Self::LONGEST_NAP);
            self.checkpoint()?;
        }
        Ok(())
    }

    fn end(&self, reason: String) -> anyhow::Error {
        self.has_ended_elsewhere.set(UserGuard::is_user_elsewhere());
        self.end_by_user.replace(Some(reason.clone()));
        anyhow!(reason)
    }
}
