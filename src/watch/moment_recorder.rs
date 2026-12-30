use std::time::{Duration, Instant};

use anyhow::Result;

use super::models::{Moment, Timeline, WindowEvent};
use crate::look::SceneCapturer;
use crate::screen::{Frame, FrameComparer, ImageEncoder};
use crate::view::Scene;
use crate::window::{WindowFinder, WindowInfo};

pub struct MomentRecorder {
    scene: Scene,
    started_at: Instant,
    last_kept: Option<Frame>,
    known_windows: Vec<WindowInfo>,
    timeline: Timeline,
}

impl MomentRecorder {
    const CAPACITY: usize = 150;

    pub fn new(scene: Scene) -> Self {
        Self {
            scene,
            started_at: Instant::now(),
            last_kept: None,
            known_windows: WindowFinder::list(),
            timeline: Timeline::default(),
        }
    }

    pub fn tick(&mut self) -> Result<()> {
        self.note_window_changes();
        let frame = SceneCapturer::capture(&self.scene)?;
        let has_changed = self.last_kept.as_ref().is_none_or(|last_kept| {
            FrameComparer::compare(last_kept, &frame).is_noticeable_in(frame.area)
        });
        if has_changed {
            self.timeline.change_count += usize::from(self.last_kept.is_some());
            self.timeline.moments.push(Moment {
                at: self.started_at.elapsed(),
                image: ImageEncoder::encode(&frame, self.scene.detail, self.scene.zoom)?,
            });
            self.last_kept = Some(frame);
            self.thin_out_beyond_capacity();
        }
        Ok(())
    }

    pub fn take_timeline(&mut self) -> Timeline {
        std::mem::take(&mut self.timeline)
    }

    pub fn time_since_last_unread_change(&self) -> Option<Duration> {
        self.timeline
            .moments
            .last()
            .map(|moment| self.started_at.elapsed().saturating_sub(moment.at))
    }

    fn thin_out_beyond_capacity(&mut self) {
        if self.timeline.moments.len() > Self::CAPACITY {
            let mut position = 0;
            self.timeline.moments.retain(|_| {
                position += 1;
                position % 2 == 0
            });
        }
    }

    fn note_window_changes(&mut self) {
        let windows = WindowFinder::list();
        let at = self.started_at.elapsed();
        let opened = windows
            .iter()
            .filter(|window| !self.known_windows.iter().any(|known| known.id == window.id))
            .map(|window| format!("window opened: {window}"));
        let closed = self
            .known_windows
            .iter()
            .filter(|known| !windows.iter().any(|window| known.id == window.id))
            .map(|window| format!("window closed: {window}"));
        let renamed = windows
            .iter()
            .filter(|window| {
                self.known_windows
                    .iter()
                    .any(|known| known.id == window.id && known.title != window.title)
            })
            .map(|window| format!("title changed: {window}"));
        let events: Vec<WindowEvent> = opened
            .chain(closed)
            .chain(renamed)
            .map(|text| WindowEvent { at, text })
            .collect();
        self.timeline.events.extend(events);
        self.known_windows = windows;
    }
}
