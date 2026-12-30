use anyhow::Result;

use crate::geometry::Area;
use crate::look::SceneCapturer;
use crate::screen::{Frame, WatchedApp};
use crate::view::Scene;
use crate::window::{ConsoleCommands, WindowId, WorkMeter};

pub struct AppAtWork<'act, F> {
    pub find_scene: F,
    pub window: Option<WindowId>,
    pub meter: Option<WorkMeter>,
    pub commands: &'act mut ConsoleCommands,
    pub waits_for_every_command: bool,
    pub place_that_never_rests: Option<Area>,
}

impl<F: Fn() -> Result<Scene>> WatchedApp for AppAtWork<'_, F> {
    fn capture(&mut self) -> Result<Frame> {
        SceneCapturer::capture(&(self.find_scene)()?)
    }

    fn is_frozen(&mut self) -> bool {
        (self.find_scene)().is_ok_and(|scene| SceneCapturer::is_app_frozen(&scene))
    }

    fn is_working(&mut self) -> bool {
        self.meter.as_mut().is_some_and(WorkMeter::is_app_working)
    }

    fn is_running_command(&mut self) -> bool {
        self.window.is_some_and(|window| {
            if self.waits_for_every_command {
                self.commands.has_any_running_in(window)
            } else {
                self.commands.has_new_one_running_in(window)
            }
        })
    }

    fn place_that_never_rests(&self) -> Option<Area> {
        self.place_that_never_rests
    }
}
