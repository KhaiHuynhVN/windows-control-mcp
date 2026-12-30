use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use super::models::Timeline;
use super::moment_recorder::MomentRecorder;
use crate::screen::KeepAwake;
use crate::view::Scene;

pub struct Recording {
    pub scene: Scene,
    recorder: Arc<Mutex<MomentRecorder>>,
    last_read_at: Arc<Mutex<Instant>>,
    is_stopped: Arc<AtomicBool>,
}

impl Recording {
    pub const LONGEST_UNREAD: Duration = Duration::from_secs(600);
    const TICK_INTERVAL: Duration = Duration::from_millis(200);

    pub fn start(scene: Scene) -> Self {
        let recording = Self {
            recorder: Arc::new(Mutex::new(MomentRecorder::new(scene.clone()))),
            last_read_at: Arc::new(Mutex::new(Instant::now())),
            is_stopped: Arc::new(AtomicBool::new(false)),
            scene,
        };
        let recorder = Arc::clone(&recording.recorder);
        let last_read_at = Arc::clone(&recording.last_read_at);
        let is_stopped = Arc::clone(&recording.is_stopped);
        thread::spawn(move || {
            let _awake = KeepAwake::begin();
            while !is_stopped.load(Ordering::Relaxed) {
                let _ = recorder
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .tick();
                thread::sleep(Self::TICK_INTERVAL);
                let unread_for = last_read_at
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .elapsed();
                if unread_for >= Self::LONGEST_UNREAD {
                    is_stopped.store(true, Ordering::Relaxed);
                }
            }
        });
        recording
    }

    pub fn read(&self) -> Timeline {
        *self
            .last_read_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Instant::now();
        self.recorder
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_timeline()
    }

    pub fn has_unread_change_at_rest_for(&self, rest: Duration) -> bool {
        self.recorder
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .time_since_last_unread_change()
            .is_some_and(|time| time >= rest)
    }

    pub fn has_ended_unread(&self) -> bool {
        self.is_stopped.load(Ordering::Relaxed)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.is_stopped.store(true, Ordering::Relaxed);
    }
}
