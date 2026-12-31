use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use super::models::{Moment, Timeline, WatchMode, WatchRequest};
use super::moment_recorder::MomentRecorder;
use super::recording::Recording;
use crate::act::{ConditionChecker, Focus};
use crate::desktop::Desktop;
use crate::look::{LookRequest, SceneFinder};
use crate::report::Report;
use crate::screen::{Detail, KeepAwake};
use crate::view::Scene;

pub struct Watcher;

impl Watcher {
    const TICK_INTERVAL: Duration = Duration::from_millis(100);
    const REST_AFTER_CHANGE: Duration = Duration::from_millis(600);
    const DEFAULT_SECONDS: f64 = 3.0;
    const SHORTEST_SECONDS: f64 = 0.2;
    const LONGEST_SECONDS: f64 = 60.0;
    const DEFAULT_FRAMES: usize = 5;
    const MOST_FRAMES: usize = 12;

    pub fn watch(
        desktop: &mut Desktop,
        request: &WatchRequest,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<Report> {
        let frame_count = request
            .frames
            .unwrap_or(Self::DEFAULT_FRAMES)
            .clamp(1, Self::MOST_FRAMES);
        match request.mode.unwrap_or_default() {
            WatchMode::Now => Self::watch_now(desktop, request, frame_count, is_cancelled),
            WatchMode::Start => {
                let scene = Self::scene(desktop, request)?;
                let mut report = Report::default();
                report.add_text(format!(
                    "recording {} in the background; call watch with mode=read to see what changed",
                    scene.title
                ));
                desktop.recording = Some(Recording::start(scene));
                Ok(report)
            }
            WatchMode::Read => {
                let recording = desktop
                    .recording
                    .as_ref()
                    .context("nothing is being recorded; call watch with mode=start first")?;
                let longest_wait = request
                    .seconds
                    .unwrap_or_default()
                    .clamp(0.0, Self::LONGEST_SECONDS);
                Self::wait_for_change_at_rest(
                    recording,
                    Duration::from_secs_f64(longest_wait),
                    is_cancelled,
                )?;
                let has_ended = recording.has_ended_unread();
                let (scene, timeline) = (recording.scene.clone(), recording.read());
                let mut report = Self::tell(desktop, scene, timeline, frame_count);
                if has_ended {
                    desktop.recording = None;
                    report.add_text(format!(
                        "this recording ended by itself after {} minutes without a read",
                        Recording::LONGEST_UNREAD.as_secs() / 60
                    ));
                }
                Ok(report)
            }
            WatchMode::Ring | WatchMode::RingOff => {
                bail!("only the server itself can listen for the user's ring")
            }
            WatchMode::Stop => {
                let was_recording = desktop.recording.take().is_some();
                let mut report = Report::default();
                report.add_text(if was_recording {
                    "the recording ended"
                } else {
                    "nothing was being recorded"
                });
                Ok(report)
            }
        }
    }

    fn wait_for_change_at_rest(
        recording: &Recording,
        longest_wait: Duration,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<()> {
        let started_at = Instant::now();
        while started_at.elapsed() < longest_wait
            && !recording.has_ended_unread()
            && !recording.has_unread_change_at_rest_for(Self::REST_AFTER_CHANGE)
        {
            ensure!(!is_cancelled(), "the client cancelled this call");
            thread::sleep(Self::TICK_INTERVAL);
        }
        Ok(())
    }

    fn watch_now(
        desktop: &mut Desktop,
        request: &WatchRequest,
        frame_count: usize,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<Report> {
        if let Some(condition) = &request.until {
            ConditionChecker::ensure_complete(condition)?;
        }
        let duration = Duration::from_secs_f64(
            request
                .seconds
                .unwrap_or(Self::DEFAULT_SECONDS)
                .clamp(Self::SHORTEST_SECONDS, Self::LONGEST_SECONDS),
        );
        let scene = Self::scene(desktop, request)?;
        let watched_view = desktop
            .views
            .remember(
                scene.clone(),
                scene.area.width as u32,
                scene.area.height as u32,
            )
            .to_string();
        let focus = Focus {
            view: Some(&watched_view),
            ..Focus::default()
        };
        let _awake = KeepAwake::begin();
        let mut recorder = MomentRecorder::new(scene.clone());
        recorder.tick()?;
        let started_at = Instant::now();
        let mut is_condition_met = false;
        while started_at.elapsed() < duration && !is_condition_met {
            ensure!(!is_cancelled(), "the client cancelled this call");
            is_condition_met = request
                .until
                .as_ref()
                .is_some_and(|condition| ConditionChecker::holds(desktop, focus, condition));
            thread::sleep(Self::TICK_INTERVAL);
            let _ = recorder.tick();
        }
        let timeline = recorder.take_timeline();
        let mut report = Report::default();
        if request.until.is_some() {
            report.add_text(format!(
                "the until condition {} after {:.1}s",
                if is_condition_met {
                    "held"
                } else {
                    "did not hold"
                },
                started_at.elapsed().as_secs_f64()
            ));
        }
        report.append(Self::tell(desktop, scene, timeline, frame_count));
        Ok(report)
    }

    fn scene(desktop: &Desktop, request: &WatchRequest) -> Result<Scene> {
        SceneFinder::find(
            desktop,
            &LookRequest {
                target: request.target.clone(),
                region: request.region,
                view: request.view.clone(),
                detail: Some(request.detail.unwrap_or(Detail::Low)),
                ..LookRequest::default()
            },
        )
    }

    fn tell(desktop: &mut Desktop, scene: Scene, timeline: Timeline, frame_count: usize) -> Report {
        let mut report = Report::default();
        report.add_text(format!(
            "{}: the picture changed {} times",
            scene.title, timeline.change_count
        ));
        if !timeline.events.is_empty() {
            report.add_text(
                timeline
                    .events
                    .iter()
                    .map(|event| format!("{:.1}s {}", event.at.as_secs_f64(), event.text))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        let shown = Self::spread(timeline.moments, frame_count);
        let last_position = shown.len().saturating_sub(1);
        for (position, moment) in shown.into_iter().enumerate() {
            let time = format!("{:.1}s", moment.at.as_secs_f64());
            if position == last_position {
                let view =
                    desktop
                        .views
                        .remember(scene.clone(), moment.image.width, moment.image.height);
                report.add_text(format!("{time}, {view}: latest state, usable in act"));
            } else {
                report.add_text(time);
            }
            report.add_image(moment.image);
        }
        report
    }

    fn spread(moments: Vec<Moment>, wanted: usize) -> Vec<Moment> {
        let count = moments.len();
        if count <= wanted {
            return moments;
        }
        let last = count - 1;
        let chosen: Vec<usize> = match wanted {
            1 => vec![last],
            _ => (0..wanted).map(|slot| slot * last / (wanted - 1)).collect(),
        };
        moments
            .into_iter()
            .enumerate()
            .filter(|(position, _)| chosen.contains(position))
            .map(|(_, moment)| moment)
            .collect()
    }
}
