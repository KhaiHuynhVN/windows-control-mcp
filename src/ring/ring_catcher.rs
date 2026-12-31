use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use tokio::sync::watch;

use super::models::{Desk, Ring};
use super::newest_listener::NewestListener;
use crate::element::ElementReader;
use crate::geometry::Point;
use crate::look::{SceneCapturer, SceneFinder};
use crate::prompter::TextPresenter;
use crate::screen::{Detail, ImageEncoder};
use crate::window::WindowFinder;

pub struct RingCatcher {
    desk: watch::Sender<Desk>,
    newest_listener: NewestListener,
    element_reader: Option<ElementReader>,
}

impl RingCatcher {
    const TIME_FOR_APP_TO_SHOW_SELECTION: Duration = Duration::from_millis(150);
    const NOTE_WHILE_AGENT_LOOKS: &'static str = "Đang xem…";
    const LONGEST_NOTE_WHILE_AGENT_LOOKS: Duration = Duration::from_secs(180);
    const NOTE_WHILE_AGENT_IS_AWAY: &'static str =
        "Đã nhận. Nếu lâu không thấy trả lời, xem lại Claude nhé.";
    const SHORT_NOTE: Duration = Duration::from_secs(8);

    pub fn new(desk: watch::Sender<Desk>, newest_listener: NewestListener) -> Self {
        Self {
            desk,
            newest_listener,
            element_reader: ElementReader::new().ok(),
        }
    }

    pub fn catch_all(&self, places: &mpsc::Receiver<Point>) {
        places
            .iter()
            .filter(|_| self.newest_listener.is_this_process())
            .for_each(|place| {
                let rang_at = Instant::now();
                self.confirm();
                thread::sleep(
                    Self::TIME_FOR_APP_TO_SHOW_SELECTION.saturating_sub(rang_at.elapsed()),
                );
                let wanted_detail = self.desk.borrow().wanted_detail();
                match self.catch(place, wanted_detail) {
                    Ok(ring) => self.desk.send_modify(|desk| desk.put(ring, rang_at)),
                    Err(error) => {
                        let note = format!("Không chụp được màn hình: {error:#}");
                        let _ = TextPresenter::show_note(&note, Self::SHORT_NOTE);
                    }
                }
            });
    }

    fn confirm(&self) {
        let (note, stays_for) = if self.desk.borrow().is_someone_waiting() {
            (
                Self::NOTE_WHILE_AGENT_LOOKS,
                Self::LONGEST_NOTE_WHILE_AGENT_LOOKS,
            )
        } else {
            (Self::NOTE_WHILE_AGENT_IS_AWAY, Self::SHORT_NOTE)
        };
        let _ = TextPresenter::show_note(note, stays_for);
    }

    fn catch(&self, place: Point, wanted_detail: Detail) -> Result<Ring> {
        let scene = SceneFinder::monitor_at(place, wanted_detail)?;
        thread::scope(|scope| {
            let passage = scope.spawn(|| self.element_reader.as_ref()?.passage_around(place));
            let frame = SceneCapturer::capture(&scene)?;
            let image = ImageEncoder::encode(&frame, scene.detail, scene.zoom)?;
            Ok(Ring {
                place,
                window: WindowFinder::at(place),
                passage: passage.join().ok().flatten(),
                scene: scene.clone(),
                image,
            })
        })
    }
}
